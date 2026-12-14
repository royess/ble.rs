#[path = "word_colors.rs"]
pub(super) mod word_colors;
#[path = "quoted_literal.rs"]
pub(super) mod quoted_literal;
use quoted_literal::double_quoted_literal;
#[path = "tree_links.rs"]
pub(super) mod tree_links;
#[path = "word_plan.rs"]
pub(super) mod word_plan;
#[path = "transition_rows.rs"]
pub(super) mod transition_rows;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::ops::{Range, RangeInclusive};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported highlight table")
}

fn number(s: &str) -> io::Result<usize> {
    s.parse().map_err(|_| unsupported())
}

// Group literal words by parsed context. The shell checks active aliases and
// command-specific highlighters before using a representative's color.
fn literal_word(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with(['-', '#'])
        && word.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '.' | '-' | '+' | '@' | '/' | ':' | '#' | ',')
                || (!c.is_ascii() && !c.is_control())
        })
}

// The shell colors each slash component separately. Basenames (including
// single-quoted ones) have a single file class and source character width.
fn filename_operand(word: &str) -> Option<&str> {
    if let Some(quoted) = word.strip_prefix('\'').and_then(|w| w.strip_suffix('\'')) {
        return (!quoted.contains(['\'', '/'])).then_some(quoted);
    }
    (literal_word(word) && !word.contains(['/', ':', ','])).then_some(word)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FileClass {
    Absent,
    Directory,
    Sticky,
    Regular,
    Setuid,
    Setgid,
    Fifo,
    Socket,
    Block,
    Character,
}

fn filename_class(path: &str, classify_files: bool) -> Option<FileClass> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) if classify_files => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(FileClass::Absent),
        _ => return None,
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let kind = meta.file_type();
        // A symlink can point into /proc/self/fd. Only Bash can observe
        // its own descriptors when distinguishing a link from an orphan.
        if kind.is_symlink() {
            return None;
        }
        let mode = meta.mode();
        if kind.is_dir() {
            Some(if mode & 0o1000 != 0 {
                FileClass::Sticky
            } else {
                FileClass::Directory
            })
        } else if kind.is_file() {
            match mode {
                n if n & 0o4000 != 0 => Some(FileClass::Setuid),
                n if n & 0o2000 != 0 => Some(FileClass::Setgid),
                n if n & 0o111 == 0 => Some(FileClass::Regular),
                // Bash checks effective execute permission, including ACLs.
                _ => None,
            }
        } else if kind.is_fifo() {
            Some(FileClass::Fifo)
        } else if kind.is_socket() {
            Some(FileClass::Socket)
        } else if kind.is_block_device() {
            Some(FileClass::Block)
        } else if kind.is_char_device() {
            Some(FileClass::Character)
        } else {
            None
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

// A relative path list with nonexistent roots has only default color runs.
// Preserve every component boundary, since Bash stores those runs in its
// syntax tree even when two neighboring colors are equal.
fn compound_path(word: &str) -> Option<(Vec<(usize, usize)>, Vec<usize>)> {
    if !word.contains([':', ','])
        || word.starts_with('-')
        || word.contains("://")
        || !word.bytes().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, b'_' | b'.' | b'-' | b'+' | b'/' | b':' | b',' | b'{' | b'}' | b'@')
        })
    {
        return None;
    }
    let root = word.split('/').next()?;
    if root.is_empty()
        || root.contains('{') && root.contains('}') && (root.contains(',') || root.contains(".."))
    {
        // Expansion of the whole first prefix must have a known spelling.
        return None;
    }
    let mut roots = vec![(0, root.len())];
    let mut marks = Vec::new();
    let mut pos = 0;
    for part in word.split([':', ',']) {
        if pos == word.len() {
            break;
        }
        if part.contains("..") && part.contains('{') && part.contains('}') {
            return None;
        }
        marks.push(pos);
        if !part.is_empty() {
            let path_root = part.split('/').next()?;
            if path_root.is_empty() {
                return None;
            }
            roots.push((pos, path_root.len()));
            for (i, _) in part.match_indices('/') {
                if i + 1 < part.len() {
                    marks.push(pos + i + 1);
                }
            }
        }
        pos += part.len() + 1;
    }
    roots.dedup();
    Some((roots, marks))
}

// Only keep references whose expansion can be checked without evaluating
// the word. The shell rejects live bindings, loaders and positional values.
fn simple_reference(word: &str) -> bool {
    let Some(name) = word.strip_prefix('$') else {
        return false;
    };
    matches!(name.as_bytes(), [b'1'..=b'9'])
        || (matches!(name.as_bytes().first(), Some(b'a'..=b'z'))
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
}

// These patterns need no expansion for condition colors. The shell
// checks the live bindings of references before accepting a group.
fn condition_group(word: &str) -> Option<&str> {
    if simple_reference(word)
        || word.strip_prefix("$_").is_some_and(|tail| {
            !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
    {
        Some(word)
    } else {
        // Only static globs. Reject incomplete classes, nested POSIX
        // classes and expansions, which still need the shell painter.
        let mut pattern = false;
        let mut bytes = word.bytes();
        while let Some(c) = bytes.next() {
            match c {
                b'*' | b'?' => pattern = true,
                b'$' => {
                    // ANSI-C quoted whitespace is literal even next to a glob.
                    if !matches!(
                        (bytes.next(), bytes.next(), bytes.next(), bytes.next()),
                        (Some(b'\''), Some(b'\\'), Some(b'n' | b't'), Some(b'\''))
                    ) {
                        return None;
                    }
                }
                b'[' => {
                    let mut member = false;
                    loop {
                        match bytes.next()? {
                            b']' if member => break,
                            b if b.is_ascii_alphanumeric() || b == b'_' => member = true,
                            _ => return None,
                        }
                    }
                    pattern = true;
                }
                b if b.is_ascii_alphanumeric() || b"_./+@:-".contains(&b) => {}
                _ => return None,
            }
        }
        pattern.then_some("*")
    }
}

fn identifier(name: &str) -> bool {
    matches!(
        name.as_bytes().first(),
        Some(b'a'..=b'z' | b'A'..=b'Z' | b'_')
    ) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

// A fully quoted RHS is a single path component, even when it contains
// slashes. Exclude list separators: their detection populates the eval cache.
fn quoted_assignment(word: &str) -> Option<(usize, Cow<'_, str>)> {
    let (name, rhs) = word.split_once('=')?;
    if !identifier(name) || rhs.len() > 512 || rhs.contains([':', ',']) || !rhs.is_ascii() {
        return None;
    }
    let value = if let Some(s) = rhs.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        if s.contains('\'') {
            return None;
        }
        Cow::Borrowed(s)
    } else if let Some(s) = rhs.strip_prefix("$'").and_then(|s| s.strip_suffix('\'')) {
        let mut literal = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            literal.push(match c {
                '\'' => return None,
                '\\' => match chars.next()? {
                    't' => '\t',
                    'n' => '\n',
                    'r' => '\r',
                    '\\' => '\\',
                    _ => return None,
                },
                _ => c,
            });
        }
        Cow::Owned(literal)
    } else {
        Cow::Owned(double_quoted_literal(rhs)?)
    };
    Some((name.len() + 1, value))
}

fn assignment_group(word: &str) -> Option<(usize, &str)> {
    let (name, rhs) = word.split_once('=')?;
    if !identifier(name) {
        return None;
    }
    if rhs.is_empty() {
        Some((name.len() + 1, "!"))
    } else if simple_reference(rhs)
        || rhs.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
    {
        Some((name.len() + 1, rhs))
    } else {
        None
    }
}

// A list of bare scalar references has fixed source boundaries even
// when the expansion is empty. Bash verifies the values and paths at use.
fn assignment_list<'a>(word: &'a str, child: &str) -> Option<(usize, Cow<'a, str>)> {
    let (lhs, rhs) = word.split_once('=')?;
    if rhs.len() > 512 || !rhs.contains([':', ',']) || rhs.ends_with([':', ',']) {
        return None;
    }
    // A numeric subscript must be the last child, ending just before '='.
    if let Some((name, index)) = lhs.split_once('[') {
        let index = index.strip_suffix(']')?;
        if !identifier(name) || index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit())
            || child.parse::<usize>().ok()? != rhs.len() + 1
        {
            return None;
        }
    } else if child != "-1" || !identifier(lhs) {
        return None;
    }
    let mut runs = String::new();
    for part in rhs.split_inclusive([':', ',']) {
        let name = part.strip_prefix('$')?.trim_end_matches([':', ',']);
        if !identifier(name) || name == "_" {
            return None;
        }
        if part.ends_with([':', ',']) {
            runs.push_str(&format!("{}:d,", part.len()));
        }
    }
    Some((lhs.len() + 1, Cow::Owned(format!("$:{runs};{rhs}"))))
}

// Encode one unsplit RHS as colon-delimited pieces. No shell source is
// evaluated. The caller checks every scalar and the final path at use.
fn assignment_parts(word: &str) -> Option<(usize, Cow<'_, str>)> {
    let (name, mut rhs) = word.split_once('=')?;
    if !identifier(name) || !rhs.starts_with('$') || rhs.len() > 512 {
        return None;
    }
    let mut plan = String::from("$@");
    while !rhs.is_empty() {
        if let Some(rest) = rhs.strip_prefix(r"$'\n'") {
            plan.push_str("n:");
            rhs = rest;
        } else if let Some(rest) = rhs.strip_prefix('\'') {
            let (literal, tail) = rest.split_once('\'')?;
            if !literal.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-?".contains(&c)) {
                return None;
            }
            plan.push('+');
            plan.push_str(literal);
            plan.push(':');
            rhs = tail;
        } else {
            let rest = rhs.strip_prefix('$')?;
            let end = rest.find(['$', '\'']).unwrap_or(rest.len());
            let var = &rest[..end];
            if !identifier(var) || var.starts_with(|c: char| c.is_ascii_uppercase()) || var == "_" {
                return None;
            }
            plan.push('$');
            plan.push_str(var);
            plan.push(':');
            rhs = &rest[end..];
        }
    }
    Some((name.len() + 1, Cow::Owned(plan)))
}

// The stock simple-word and separated-path grammars both require a
// complete first element. Neither accepts a parenthesis, arithmetic
// substitution or a parameter operator at the start of an assignment RHS.
fn nested_assignment(word: &str, child: &str) -> bool {
    let Some((name, rhs)) = word.split_once('=') else {
        return false;
    };
    if !identifier(name) {
        return false;
    }
    match child {
        "nnone" => rhs.starts_with('('),
        "n$((" => rhs.starts_with("$(("),
        "n${" => parameter_operator(rhs),
        _ => false,
    }
}

fn parameter_operator(word: &str) -> bool {
    let Some(param) = word.strip_prefix("${") else {
        return false;
    };
    let param = param.strip_prefix(['#', '!']).unwrap_or(param);
    let Some(i) = param.find(['[', ':', '%', '#', '/']) else {
        return false;
    };
    identifier(&param[..i]) || matches!(&param.as_bytes()[..i], [b'1'..=b'9' | b'@'])
}

// A quote containing an operator cannot match the stock simple-word
// grammar. Require the operator at the start so no path prefix is lost.
fn nested_operand(word: &str, child: &str) -> bool {
    match child {
        "n${" => parameter_operator(word),
        "n$((" => word.starts_with("$(("),
        "nnone" => word
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| s.starts_with("$((") || parameter_operator(s)),
        _ => false,
    }
}

// The stock declaration painter also handles commands by basename. Only
// the first option is independent of previous arguments and stop markers.
fn declaration_operand(word: &str, first: bool) -> bool {
    identifier(word)
        || word == "''"
        || word.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).is_some_and(identifier)
        || (first && matches!(word.as_bytes(), [b'-' | b'+', b'a'..=b'z' | b'A'..=b'Z']))
}

// A later option can evaluate earlier operands again and populate the
// expansion cache. Only group a complete, flat list of literal operands.
fn declaration_span(cmd: &str, tail: &str) -> usize {
    if !matches!(cmd.rsplit('/').next(), Some("declare" | "local" | "export" | "typeset" | "readonly")) {
        return 0;
    }
    let args = tail.split(['\n', ';', '|', '&']).next().unwrap_or("");
    if !args.starts_with([' ', '\t']) {
        return 0;
    }
    for (i, word) in args.split([' ', '\t']).filter(|s| !s.is_empty()).enumerate() {
        if !declaration_operand(word, i == 0) {
            return 0;
        }
    }
    args.len()
}

// These are the static operands skipped by highlight-filename.wattr.
// Bracket expressions and expansions can populate the shell evaluation cache.
fn static_operand(word: &str) -> bool {
    matches!(word, "''" | "' '")
        || (!word.is_empty()
            && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./+@:*?-".contains(&b)))
}

fn literal_groups(
    input: &str,
    kinds: [&str; 7],
    file_mode: &str,
    nested: bool,
    declarations: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut fields = input.split_terminator('\0');
    let text = fields.next().ok_or_else(unsupported)?;
    let tree = fields.next().ok_or_else(unsupported)?;
    let attrs: Vec<_> = fields.next().ok_or_else(unsupported)?.split('\n').collect();
    if fields.next().is_some() {
        return Err(unsupported());
    }
    group_cells(text, tree.split('\n'), &attrs, kinds, &[], file_mode, nested, declarations, out)
}

// The loadable builtin supplies live cells. The CLI supplies delimited rows.
pub(super) fn group_cells<'a>(
    text: &str,
    tree: impl Iterator<Item = &'a str>,
    attrs: &[&str],
    [command, argument, condition, function_name, value, assignment, declaration]: [&str; 7],
    syntax_only: &[&str],
    file_mode: &str,
    nested: bool,
    declarations: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let paths = matches!(file_mode, "files-paths" | "check-missing-paths");
    let file_mode = file_mode.strip_suffix("-paths").unwrap_or(file_mode);
    let mut offsets: Vec<_> = text.char_indices().map(|(index, _)| index).collect();
    if attrs.len() != offsets.len() {
        return Err(unsupported());
    }
    offsets.push(text.len());
    let mut groups = BTreeMap::new();
    let mut decls = BTreeMap::new();
    let mut operands = BTreeMap::new();
    let mut command_end = 0;
    let mut decl_end = 0;
    let mut simple = BTreeMap::new();
    let mut files = BTreeMap::new();
    let mut plans = Vec::new();
    let mut observed = BTreeMap::new();
    let mut commands = vec![None; attrs.len() + 1];
    let mut remaining = false;
    let mut words = 0;
    let mut end = 0usize;
    for entry in tree {
        end += 1;
        if entry.is_empty() {
            continue;
        }
        let row: Vec<_> = entry.split_ascii_whitespace().collect();
        if row.is_empty() || row.len() % 5 != 0 || end > attrs.len() {
            return Err(unsupported());
        }
        let at = |length: &str| -> io::Result<(usize, &str)> {
            let begin = end.checked_sub(number(length)?).ok_or_else(unsupported)?;
            Ok((begin, &text[offsets[begin]..offsets[end]]))
        };
        // Previous-sibling links in the compact tree reference its first node.
        commands[end] = if row[0] == command {
            command_end = end;
            let (_, word) = at(row[1])?;
            if declarations {
                decl_end = offsets[end] + declaration_span(word, &text[offsets[end]..]);
            }
            literal_word(word).then_some(word)
        } else {
            row[3]
                .parse::<usize>()
                .ok()
                .and_then(|distance| end.checked_sub(distance))
                .and_then(|previous| commands[previous])
        };
        // The child ends in the same cell. Resolve only the outer color.
        if nested && row.len() == 10 && row[2] == "0" && row[4] == "-" {
            let (_, word) = at(row[1])?;
            let kind = row[0];
            if (kind == assignment && nested_assignment(word, row[5]))
                || ((kind == condition || kind == value) && nested_operand(word, row[5]))
            {
                simple.entry((0, Cow::Borrowed("()"))).or_insert_with(Vec::new).push(end);
                words += 1;
                remaining = true;
                continue;
            }
            if kind == argument && nested_operand(word, row[5]) {
                if let Some(cmd) = commands[end] {
                    groups
                        .entry((cmd, kind, "()", "", 0))
                        .or_insert_with(Vec::new)
                        .push(end);
                    words += 1;
                    remaining = true;
                    continue;
                }
            }
        }
        // A single quoted reference shares its end with the quote node.
        // Group the outer argument only. The shell retains its sibling link
        // and verifies the expansion cache before reusing an empty result.
        if !declaration.is_empty()
            && row.len() == 10
            && row[0] == argument
            && row[2] == "0"
            && row[4] == "-"
            && row[5..] == ["nnone", row[1], "-1", "-1", "-"]
        {
            if let Some(cmd) = commands[end] {
                let (_, word) = at(row[1])?;
                if word
                    .strip_prefix("\"$")
                    .and_then(|s| s.strip_suffix('"'))
                    .is_some_and(|name| {
                        identifier(name) || matches!(name.as_bytes(), [b'1'..=b'9' | b'@'])
                    })
                {
                    groups
                        .entry((cmd, argument, word, "", 0))
                        .or_insert_with(Vec::new)
                        .push(end);
                    words += 1;
                    remaining = true;
                    continue;
                }
            }
        }
        // The last node can be changed by replacing its trailing attribute.
        // Other pending numeric nodes in this cell still need the shell.
        let index = row.len() - 5;
        remaining |= row[..index]
            .chunks_exact(5)
            .any(|n| n[0].bytes().all(|b| b.is_ascii_digit()) && n[4] == "-");
        let kind = row[index];
        if row[index + 4] != "-" || !kind.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let (begin, word) = at(row[index + 1])?;
        let leaf = row[index + 2] == "-1";
        if declarations && offsets[end] <= decl_end && index == 0 && leaf
            && (kind == declaration || kind == argument) && declaration_operand(word, true)
        {
            if let Some(cmd) = commands[end] {
                decls.entry((cmd, word)).or_insert_with(Vec::new).push(end);
                words += 1;
                remaining = true;
                continue;
            }
        }
        // The stock local painter treats bare identifiers independently
        // of the surrounding options. Bash resolves each live global face.
        if index == 0
            && leaf
            && kind == declaration
            && commands[end] == Some("local")
            && identifier(word)
        {
            groups
                .entry(("local", kind, word, "", index))
                .or_insert_with(Vec::new)
                .push(end);
            words += 1;
            remaining = true;
            continue;
        }
        // A bracket pattern can have a child ending earlier. Updating the
        // last field of this single-node cell preserves that child link.
        if !assignment.is_empty() && index == 0 {
            let key = if kind == assignment && leaf {
                assignment_group(word)
                    .map(|(width, value)| (width, Cow::Borrowed(value)))
                    .or_else(|| {
                        // Use the same missing-file proof as literal arguments.
                        // Only the in-process adapter understands the $! marker.
                        if syntax_only.is_empty() || file_mode == "default" {
                            return None;
                        }
                        let (width, path) = quoted_assignment(word)?;
                        let root = path.split('/').next()?;
                        if root.is_empty() || filename_class(root, false) != Some(FileClass::Absent) {
                            return None;
                        }
                        Some((width, Cow::Borrowed("$!")))
                    })
                    .or_else(|| assignment_parts(word))
                    .or_else(|| assignment_list(word, row[2]))
            } else if kind == assignment {
                assignment_list(word, row[2])
            } else if leaf && syntax_only.contains(&kind) && static_operand(word) {
                // Reuse the default-color group and its pending-input guard.
                Some((0, Cow::Borrowed("*")))
            } else if kind == condition {
                condition_group(word).map(|value| (0, Cow::Borrowed(value)))
            } else {
                None
            };
            if let Some(key) = key {
                simple.entry(key).or_insert_with(Vec::new).push(end);
                words += 1;
                remaining = true;
                continue;
            }
        }
        if paths && word.contains([':', ',']) {
            let rhs = word
                .split_once('=')
                .and_then(|(lhs, rhs)| {
                    (!lhs.is_empty() && lhs.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
                        .then_some(rhs)
                })
                .unwrap_or(word);
            if let Some((roots, marks)) = compound_path(rhs) {
                // Matching the actual range at use also handles an assignment RHS.
                plans.push((end - rhs.len(), end, roots, marks));
            }
        }
        let owner = if index == 0 && leaf && kind == argument {
            commands[end]
        } else if leaf && kind == value {
            Some(":value")
        } else {
            None
        };
        // Only the in-process consumer recognizes O and Q. Never infer
        // option state past another argument, redirection or expansion.
        if !syntax_only.is_empty() && kind == argument && file_mode != "default" {
            if let Some(cmd) = owner {
                let operand = if word.starts_with('-') && word.len() > 1
                    && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && command_end < begin
                    && row[3].parse::<usize>().ok() == Some(end - command_end)
                    && text[offsets[command_end]..offsets[begin]].bytes().all(|b| matches!(b, b' ' | b'\t'))
                {
                    Some(("O", word))
                } else {
                    // A slash inside one single quote is data. Leave lists
                    // to Bash because detection can populate the eval cache.
                    word.strip_prefix('\'').and_then(|w| w.strip_suffix('\''))
                        .filter(|w| !w.contains(['\'', ':', ',']))
                        .and_then(|w| w.split_once('/'))
                        .filter(|(root, _)| !root.is_empty() && *observed.entry(*root)
                            .or_insert_with(|| filename_class(root, file_mode == "files")) == Some(FileClass::Absent))
                        .map(|_| ("Q", "-"))
                };
                if let Some((tag, value)) = operand {
                    operands.entry((cmd, tag, value)).or_insert_with(Vec::new).push(end);
                    words += 1;
                    remaining = true;
                    continue;
                }
            }
        }
        if let (Some(cmd), Some(path)) = (owner, filename_operand(word)) {
            if file_mode != "default" {
                let class = *observed
                    .entry(path)
                    .or_insert_with(|| filename_class(path, file_mode == "files"));
                if let Some(class) = class {
                    // All absent filenames have color d. For an existing file
                    // the shell records its display color with the word length.
                    let width = if class == FileClass::Absent { 0 } else { end - begin };
                    files
                        .entry((cmd, index, class, width))
                        .or_insert_with(Vec::new)
                        .push(end);
                    words += 1;
                    continue;
                }
            }
        }
        let group = if leaf
            && kind == condition
            && (literal_word(word) || word.bytes().all(|c| matches!(c, b'-' | b'!' | b'=' | b']')))
        {
            // Condition literals have neither filename coloring nor expansion.
            Some(("[[", kind, "-", "", index))
        } else if leaf && kind == function_name && literal_word(word) {
            // Literal function definitions all use the same user-configured face.
            Some(("function", kind, ".", "", index))
        } else if leaf
            && kind == command
            && (literal_word(word) || matches!(word, "{" | "}" | "[["))
        {
            Some((word, kind, word, attrs[begin], index))
        } else if index == 0 && leaf && kind == argument && literal_word(word) {
            commands[end].map(|cmd| (cmd, kind, word, attrs[begin], index))
        } else {
            None
        };
        if let Some(key) = group {
            groups.entry(key).or_insert_with(Vec::new).push(end);
            words += 1;
        } else {
            remaining = true;
        }
    }
    if end != attrs.len() || words < 16 && plans.len() < 8 {
        return Err(unsupported());
    }
    let state = if remaining { "partial" } else { "full" };
    if plans.is_empty() {
        writeln!(out, "{state}")?;
    } else {
        writeln!(out, "{state} {}", plans.len())?;
        for (begin, end, roots, marks) in plans {
            write!(out, "{begin}:{end}")?;
            for (start, length) in roots {
                write!(out, " r{start}:{length}")?;
            }
            for pos in marks {
                write!(out, " {pos}")?;
            }
            writeln!(out)?;
        }
    }
    // "=" cannot be a literal command. Zero width denotes a condition.
    for ((width, value), ends) in simple {
        write!(out, "= {width} {value}")?;
        for end in ends {
            write!(out, " {end}")?;
        }
        writeln!(out)?;
    }
    // D marks a single-node declaration argument, distinct from an
    // ordinary filename group or a command with the same spelling.
    for ((cmd, word), ends) in decls {
        write!(out, "{cmd} D {word}")?;
        for end in ends {
            write!(out, " {end}")?;
        }
        writeln!(out)?;
    }
    for ((cmd, tag, word), ends) in operands {
        write!(out, "{cmd} {tag} {word}")?;
        for end in ends {
            write!(out, " {end}")?;
        }
        writeln!(out)?;
    }
    for ((cmd, _, word, _, index), ends) in groups {
        write!(out, "{cmd} {index} {word}")?;
        for end in ends {
            write!(out, " {end}")?;
        }
        writeln!(out)?;
    }
    for ((cmd, index, class, _), ends) in files {
        let tag = if class == FileClass::Absent { "-" } else { "." };
        write!(out, "{cmd} {index} {tag}")?;
        for end in ends {
            write!(out, " {end}")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn attributes(input: &str, size: usize, out: &mut impl Write) -> io::Result<()> {
    let mut lines = input.split_terminator('\n');
    let attrs = lines.next().ok_or_else(unsupported)?;
    let default = lines.next().ok_or_else(unsupported)?;
    let initial = lines.next().ok_or_else(unsupported)?;
    let mut faces = BTreeMap::new();
    for line in lines {
        let (key, value) = line.split_once(' ').ok_or_else(unsupported)?;
        faces.insert(key, value);
    }
    let mut color = initial;
    let mut count = 0;
    for attr in attrs.split(' ') {
        if !attr.is_empty() {
            color = faces.get(attr).copied().unwrap_or(default);
        }
        writeln!(out, "{color}")?;
        count += 1;
    }
    if count != size {
        return Err(unsupported());
    }
    Ok(())
}

fn word_table(
    input: &str,
    size: usize,
    words: RangeInclusive<usize>,
    dirty: Range<usize>,
    out: &mut impl Write,
) -> io::Result<()> {
    let cells: Vec<_> = input.split('\n').collect();
    if cells.len() != size {
        return Err(unsupported());
    }
    let colors = word_colors::render(&cells, words, dirty.clone())?;
    let changed = &colors[dirty];
    for color in changed {
        writeln!(out, "{color}")?;
    }
    Ok(())
}

// Only color transitions require changes to the glyphs from the plain layer.
fn transitions<'a>(
    input: &'a str,
    size: usize,
    mut previous: &'a str,
    pack: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut rows = input.split_terminator('\n');
    let mut attr = rows.next().ok_or_else(unsupported)?.split(' ');
    let mut word = rows.next().ok_or_else(unsupported)?.split(' ');
    let mut error = rows.next().ok_or_else(unsupported)?.split(' ');
    let mut changes = Vec::new();
    for i in 0..size {
        let a = attr.next().ok_or_else(unsupported)?;
        let w = word.next().ok_or_else(unsupported)?;
        let e = error.next().ok_or_else(unsupported)?;
        let color = [e, w, a]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(previous);
        if color != previous {
            if !color.bytes().all(|c| c.is_ascii_digit()) {
                return Err(unsupported());
            }
            if pack {
                changes.push((i, color));
            } else {
                writeln!(out, "{i} {color}")?;
            }
            previous = color;
        }
    }
    if attr.next().is_some()
        || word.next().is_some()
        || error.next().is_some()
        || rows.next().is_some()
    {
        return Err(unsupported());
    }
    transition_rows::write_changes(changes, out)
}

fn paint(input: &str, size: usize, styles: &[OsString], out: &mut impl Write) -> io::Result<()> {
    let (positions, cells) = input.split_once('\0').ok_or_else(unsupported)?;
    let mut positions = positions.split_ascii_whitespace();
    let mut next = positions.next().map(number).transpose()?;
    let mut glyphs = cells.split('\x1f');
    for i in 0..size {
        if next == Some(i) {
            let style = number(positions.next().ok_or_else(unsupported)?)?;
            out.write_all(styles.get(style).ok_or_else(unsupported)?.as_encoded_bytes())?;
            next = positions.next().map(number).transpose()?;
        }
        out.write_all(glyphs.next().ok_or_else(unsupported)?.as_bytes())?;
        out.write_all(&[0])?;
    }
    // A glyph containing the wire separator cannot be joined this way.
    if glyphs.next().is_some() || next.is_some() || cells.contains('\0') {
        return Err(unsupported());
    }
    out.write_all(b"end-paint\0")
}

fn node_links(input: &str, size: usize, out: &mut impl Write) -> io::Result<()> {
    tree_links::node_links(input.split('\n'), size, out)
}

fn indexed_words(input: &str, size: usize, kind: &str, out: &mut impl Write) -> io::Result<()> {
    let (text, tree) = input.split_once('\0').ok_or_else(unsupported)?;
    let cells: Vec<_> = tree.split('\n').collect();
    if word_plan::indexed_words(text, &cells, size, kind, out)? {
        Ok(())
    } else {
        Err(unsupported())
    }
}

fn command_data(input: &str, size: usize, kinds: &[&str], out: &mut impl Write) -> io::Result<()> {
    let (text, tree) = input.split_once('\0').ok_or_else(unsupported)?;
    word_plan::command_data(text, tree.split('\n'), size, kinds, out)
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    if let [op, size, palette @ ..] = args {
        if op == "paint" {
            paint(&input, number(size.to_str().ok_or_else(unsupported)?)?, palette, &mut output)?;
            return output.flush();
        }
    }
    let args: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    match args.as_slice() {
        ["quoted-literal"] => {
            let value = double_quoted_literal(&input).ok_or_else(unsupported)?;
            output.write_all(value.as_bytes())?;
            output.write_all(&[0])?;
        }
        ["words", size, first, last, beg, end] => word_table(
            &input,
            number(size)?,
            number(first)?..=number(last)?,
            number(beg)?..number(end)?,
            &mut output,
        )?,
        ["commands", size, kinds @ ..] if kinds.len() == 5 => {
            command_data(&input, number(size)?, kinds, &mut output)?;
        }
        ["indexed-words", size, kind] => indexed_words(&input, number(size)?, kind, &mut output)?,
        ["nodes", size, "links"] => node_links(&input, number(size)?, &mut output)?,
        ["nodes", size] => {
            let cells = input.split('\n');
            if cells.clone().count() != number(size)? {
                return Err(unsupported());
            }
            let nodes: Vec<_> = cells
                .enumerate()
                .filter(|(_, cell)| !cell.is_empty())
                .map(|(index, _)| index + 1)
                .collect();
            for end in nodes.into_iter().rev() {
                writeln!(output, "{end}")?;
            }
        }
        ["literal", command, argument, condition, function_name, options @ ..] => {
            let declarations = options.last() == Some(&"nested-decls");
            let nested = declarations || options.last() == Some(&"nested");
            let options = if nested { &options[..options.len() - 1] } else { options };
            let (value, mode, assignment, declaration) = match options {
                [mode] => ("", *mode, "", ""),
                [value, mode] => (*value, *mode, "", ""),
                [value, mode, assignment] => (*value, *mode, *assignment, ""),
                [value, mode, assignment, declaration] => {
                    (*value, *mode, *assignment, *declaration)
                }
                _ => return Err(unsupported()),
            };
            literal_groups(
                &input,
                [
                    command,
                    argument,
                    condition,
                    function_name,
                    value,
                    assignment,
                    declaration,
                ],
                mode,
                nested,
                declarations,
                &mut output,
            )?;
        }
        ["attributes", size] => attributes(&input, number(size)?, &mut output)?,
        ["transitions", size, previous] => {
            transitions(&input, number(size)?, previous, false, &mut output)?
        }
        ["transitions", size, previous, "checked"] => {
            let size = number(size)?;
            transitions(&input, size, previous, false, &mut output)?;
            writeln!(output, "end {size}")?;
        }
        ["transitions", size, previous, "packed"] => {
            transitions(&input, number(size)?, previous, true, &mut output)?
        }
        _ => return Err(unsupported()),
    }
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_words_preserve_order_and_stop_at_unproven_brackets() {
        let mut text = String::from("界 ");
        let mut cells = vec![String::new(); 2];
        for i in 0..20 {
            let start = text.chars().count();
            let word = format!("[{i}]+='x:y'");
            text.push_str(&word);
            text.push(' ');
            let end = start + word.len();
            cells.resize(end + 1, String::new());
            let span = i.to_string().len() + 2;
            cells[start + span - 1] = format!("nd[ {span} -1 -1 -");
            cells[end - 1] = format!("24 {} {} -1 -", word.len(), word.len() - span);
            if i == 10 {
                cells[start + span - 1] = "nd[ 9 -1 -1 -".into();
            }
        }
        let input = format!("{text}\0{}", cells.join("\n"));
        let mut out = Vec::new();
        indexed_words(&input, cells.len(), "24", &mut out).unwrap();
        let frames: Vec<_> = std::str::from_utf8(&out)
            .unwrap()
            .split_terminator('\0')
            .collect();
        assert_eq!(frames.len(), 41);
        assert_eq!(frames[0], "6 [19]+='x:y'");
        assert_eq!(frames[1], "s4");
        assert_eq!(frames[18], "-");
        assert_eq!(frames[40], "end 40");
        assert!(indexed_words(&input, cells.len() - 1, "24", &mut Vec::new()).is_err());
    }

    #[test]
    fn command_arrays_use_character_offsets_and_keep_literal_newlines() {
        let text = "a '界\n'";
        let tree = "2 1 -1 -1 d\n\n\n\n\n4 4 -1 5 -";
        let mut out = Vec::new();
        command_data(&format!("{text}\0{tree}"), 6, &["2", "4", "5", "6", "7"], &mut out).unwrap();
        let expected = ["6 ", "0 2 0", "", "", "", "", "0 2 1", "1:0 6:0 ", "a", "'界\n'", "end 3", ""];
        assert_eq!(out, expected.join("\0").as_bytes());
        out.clear();
        assert!(command_data(concat!("a\0", "2 2 -1 -1 -"), 1, &["2"], &mut out).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn pending_visits_include_noncommand_words_and_deduplicate_shared_cells() {
        let tree = "33 1 -1 -1 -\nnnone 1 -1 -1 -\n7 1 -1 -1 d\n7 2 0 -1 - 24 1 -1 -1 -";
        let mut out = Vec::new();
        command_data(&format!("abcd\0{tree}"), 4, &["2"], &mut out).unwrap();
        assert_eq!(out, b"4 1 \0\0\0\0\0end 0\0");
    }

    #[test]
    fn decodes_only_whole_literal_arguments() {
        assert_eq!(
            double_quoted_literal("\"a/b:\\\"界\\\"\\\\c\n\"").as_deref(),
            Some("a/b:\"界\"\\c\n")
        );
        for word in ["\"\"suffix", "\"x\"\"y\"", "\"$HOME\"", "\"!x\"", "\"a\\\"", "\"a\\\nb\""] {
            assert_eq!(double_quoted_literal(word), None, "{word}");
        }
    }

    #[test]
    fn declaration_lists_stop_before_dynamic_or_option_dependent_words() {
        for cmd in ["local", "bin/declare", "export", "typeset", "readonly"] {
            let args = " -v name 'TITLE' ''";
            assert_eq!(declaration_span(cmd, &format!("{args}; echo hi")), args.len());
            for tail in [" -v name -x", " -- arg", " -x $name", " a[0]", " a=b", " foo >out"] {
                assert_eq!(declaration_span(cmd, tail), 0, "{cmd}{tail}");
            }
        }
        assert_eq!(declaration_span("notdeclare", " -v name"), 0);
    }

    #[test]
    fn first_options_require_a_direct_command_and_quoted_paths_require_a_missing_root() {
        let line = "cmd -v -x 'bletest-missing/x'\n";
        let text = line.repeat(6);
        let mut tree = vec![""; text.len()];
        for pos in (0..text.len()).step_by(line.len()) {
            tree[pos + 2] = "2 3 -1 -1 -";
            tree[pos + 5] = "4 2 -1 3 -";
            tree[pos + 8] = "4 2 -1 3 -";
            tree[pos + line.len() - 2] = "4 19 -1 20 -";
        }
        let mut output = Vec::new();
        group_cells(&text, tree.into_iter(), &vec![""; text.len()],
            ["2", "4", "33", "22", "24", "7", "29"], &["77"], "files", true, true, &mut output).unwrap();
        let records = String::from_utf8(output).unwrap();
        assert!(records.contains("cmd O -v 6 "), "{records}");
        assert!(!records.contains(" O -x "));
        assert!(records.contains("cmd Q - 29 "), "{records}");
    }

    #[test]
    fn declaration_groups_keep_command_owners_and_exclude_later_options() {
        let line = "bin/declare -v name ''; local -i count -x\n";
        let text = line.repeat(6);
        let mut tree = vec![""; text.len()];
        for pos in (0..text.len()).step_by(line.len()) {
            tree[pos + 10] = "2 11 -1 -1 -";
            tree[pos + 13] = "4 2 -1 3 -";
            tree[pos + 18] = "4 4 -1 5 -";
            tree[pos + 21] = "4 2 -1 3 -";
            tree[pos + 28] = "2 5 -1 -1 -";
            tree[pos + 31] = "29 2 -1 3 -";
            tree[pos + 37] = "29 5 -1 6 -";
            tree[pos + 40] = "29 2 -1 3 -";
        }
        let attrs = vec![""; tree.len()].join("\n");
        let input = format!("{text}\0{}\0{attrs}\0", tree.join("\n"));
        let mut output = Vec::new();
        literal_groups(
            &input,
            ["2", "4", "33", "22", "24", "7", "29"],
            "files",
            true,
            true,
            &mut output,
        )
        .unwrap();
        let records = String::from_utf8(output).unwrap();
        for prefix in ["bin/declare D -v 14 ", "bin/declare D name 19 ", "bin/declare D '' 22 "] {
            assert!(records.lines().any(|line| line.starts_with(prefix)), "{records}");
        }
        assert!(!records.contains("local D "));
    }

    #[test]
    fn groups_local_names_and_preserves_quoted_argument_owners() {
        let line = "local ret; echo \"$name\" \"$1\" \"$@\" \"$?\" ";
        let text = line.repeat(4);
        let mut tree = vec![""; text.len()];
        for pos in (0..text.len()).step_by(line.len()) {
            tree[pos + 4] = "2 5 -1 -1 -";
            tree[pos + 8] = "29 3 -1 4 -";
            tree[pos + 14] = "2 4 -1 -1 -";
            tree[pos + 22] = "4 7 0 8 - nnone 7 -1 -1 -";
            tree[pos + 27] = "4 4 0 5 - nnone 4 -1 -1 -";
            tree[pos + 32] = "4 4 0 5 - nnone 4 -1 -1 -";
            tree[pos + 37] = "4 4 0 5 - nnone 4 -1 -1 -";
        }
        let attrs = vec![""; tree.len()].join("\n");
        let input = format!("{text}\0{}\0{attrs}\0", tree.join("\n"));
        let mut output = Vec::new();
        literal_groups(
            &input,
            ["2", "4", "33", "22", "24", "7", "29"],
            "files",
            false,
            false,
            &mut output,
        )
        .unwrap();
        let result = String::from_utf8(output).unwrap();
        assert!(result.starts_with("partial\n"));
        for prefix in [
            "local 0 ret 9 ",
            "echo 0 \"$name\" 23 ",
            "echo 0 \"$1\" 28 ",
            "echo 0 \"$@\" 33 ",
        ] {
            assert!(
                result.lines().any(|row| row.starts_with(prefix)),
                "{result}"
            );
        }
        assert!(!result.contains("$?"));
    }

    #[test]
    fn nested_assignments_preserve_the_child_and_reject_simple_expansions() {
        assert!(nested_assignment("a=(x y)", "nnone"));
        assert!(nested_assignment("a=$((1+2))", "n$(("));
        for word in ["x=${arr[0]}", "x=${#arr[@]}", "x=${1:-a}", "x=${s:1}"] {
            assert!(nested_assignment(word, "n${"), "{word}");
        }
        for word in ["x=${s}", "x=${#s}", "x=${s}/${a}", "x+=${a[0]}", "x[0]=${a[0]}"] {
            assert!(!nested_assignment(word, "n${"), "{word}");
        }
        let text = "界 a=() ".repeat(16);
        let mut tree = vec![""; text.chars().count()];
        for pos in (0..tree.len()).step_by(7) {
            tree[pos + 5] = "7 4 0 -1 - nnone 2 -1 -1 -";
        }
        let attrs = vec![""; tree.len()].join("\n");
        let input = format!("{text}\0{}\0{attrs}\0", tree.join("\n"));
        let mut output = Vec::new();
        literal_groups(
            &input,
            ["2", "4", "33", "22", "24", "7", "29"],
            "files",
            true,
            false,
            &mut output,
        )
        .unwrap();
        assert_eq!(output, b"partial\n= 0 () 6 13 20 27 34 41 48 55 62 69 76 83 90 97 104 111\n");
    }

    #[test]
    fn static_operands_exclude_expansions_and_bracket_patterns() {
        for word in ["var", "in", "''", "x:*", "a?b"] {
            assert!(static_operand(word));
        }
        for word in ["", "$value", "a[bc]", "a[bc]*", "a{b,c}", "~root", "a\\*"] {
            assert!(!static_operand(word));
        }
    }

    #[test]
    fn condition_groups_keep_dynamic_patterns_in_the_shell() {
        assert_eq!(condition_group("$_ble_keymap"), Some("$_ble_keymap"));
        assert_eq!(condition_group("*/vi:?"), Some("*"));
        for word in ["a[b]*", "vi_[xs]map", "[12][ab]", r"*$'\n'*"] {
            assert_eq!(condition_group(word), Some("*"));
        }
        for word in [
            "$_", "$?", "$PATH", "$a*", "a[$b]*", "$a[0]", "${a}", "$1x", "[", "[]", "[a-z]",
            "[[:alpha:]]", "vi_[a", "a]b*",
        ] {
            assert_eq!(condition_group(word), None, "{word}");
        }
    }

    #[test]
    fn quoted_assignments_require_one_literal_path() {
        for (word, expected) in [
            ("x='$v'", "$v"),
            (r#"x="dir/a b""#, "dir/a b"),
            (r"x=$' \t'", " \t"),
            (r"x=$'a\\b\n'", "a\\b\n"),
        ] {
            let (width, value) = quoted_assignment(word).unwrap();
            assert_eq!((width, value.as_ref()), (2, expected));
        }
        for word in [
            "a+='x'", "x='abc'foo", "x='a:b'", "x='a,b'", "x='a''b'",
            r#"x="$v""#, r"x=$'\x41'", r"x=$'\0'", "x=$'a'$v'b'",
        ] {
            assert_eq!(quoted_assignment(word), None, "{word}");
        }
    }

    #[test]
    fn assignment_lists_retain_source_widths_and_check_the_child_boundary() {
        let (prefix, plan) = assignment_list("a=$x:$LONG,$last", "-1").unwrap();
        assert_eq!(prefix, 2);
        assert_eq!(plan, "$:3:d,6:d,;$x:$LONG,$last");
        assert_eq!(assignment_list("a[12]=$x:$y", "6").unwrap().0, 6);
        assert!(assignment_list("a[12]=$x:$y", "5").is_none());
        assert!(assignment_list("a[idx]=$x:$y", "6").is_none());
        for word in ["a=$x", "a=$x:$1", "a=$x:", "a=$x::$y", "a=$x:$_", "a=$x,/p",
                     "a=$x:${y}", "a=$x:$y*z", "a+=$x:$y", "a=$x:$(x)", "a=$x:$y$z"] {
            assert!(assignment_list(word, "-1").is_none(), "{word}");
        }
    }

    #[test]
    fn assignment_parts_keep_variables_separate_from_literal_bytes() {
        let (prefix, plan) = assignment_parts(r"foo=$old$'\n'$part'x'").unwrap();
        assert_eq!(prefix, 4);
        assert_eq!(plan, "$@$old:n:$part:+x:");
        assert_eq!(assignment_parts("a=$_name").unwrap().1, "$@$_name:");
        for word in [
            "n=$@", "n=$1", "n=$_", "n=$HOME", "n=$a:$b", "n=$a/b", "n=$a'*'", "n=$a' '",
            "n=$a${b}", "n=$(cmd)", "n=$a'unclosed", "n=$a$'x'", "n[0]=$a",
        ] {
            assert!(assignment_parts(word).is_none(), "{word}");
        }
    }

    #[test]
    fn nested_operands_require_a_complex_expansion_at_the_start() {
        assert!(nested_operand("${a[1]}", "n${"));
        for word in [r#""${a[@]}""#, r#""${s:2}""#, r#""$((n+1))""#, r#""${@:3}""#] {
            assert!(nested_operand(word, "nnone"), "{word}");
        }
        for word in [r#""${a}""#, r#""${#s}""#, r#""src/${a[@]}""#, r#""$a:${b[0]}""#] {
            assert!(!nested_operand(word, "nnone"), "{word}");
        }
    }

    #[test]
    fn simple_assignments_require_live_shell_checks() {
        assert_eq!(assignment_group("empty="), Some((6, "!")));
        assert_eq!(assignment_group("foo=bar.txt"), Some((4, "bar.txt")));
        assert_eq!(assignment_group("x=$2"), Some((2, "$2")));
        assert_eq!(assignment_group("n=$value"), Some((2, "$value")));
        for word in [
            "bad", "1=3", "x+=3", "a[0]=1", "a=$10", "a=$0", "x=$_", "a=$PATH", "n=${x}",
            "n=~/dir", "n=a:b", "n=$?", "n=!", "n='a'", "n=*", "n=1=2",
        ] {
            assert_eq!(assignment_group(word), None, "{word}");
        }
        let text = "界 x=$1 $a ".repeat(8);
        let mut tree = vec![""; text.chars().count()];
        for pos in (0..tree.len()).step_by(10) {
            tree[pos + 5] = "7 4 -1 -1 -";
            tree[pos + 8] = "33 2 -1 -1 -";
        }
        let attrs = vec![""; tree.len()].join("\n");
        let input = format!("{text}\0{}\0{attrs}\0", tree.join("\n"));
        let mut output = Vec::new();
        literal_groups(
            &input,
            ["2", "4", "33", "22", "24", "7", "29"],
            "check-missing",
            false,
            false,
            &mut output,
        )
        .unwrap();
        assert_eq!(
            output,
            b"partial\n= 0 $a 9 19 29 39 49 59 69 79\n= 2 $1 6 16 26 36 46 56 66 76\n"
        );
    }

    #[test]
    fn groups_pending_syntax_words_at_their_actual_offsets() {
        let text = "} ]] f ".repeat(8);
        let mut tree = vec![""; text.len()];
        for pos in (0..text.len()).step_by(7) {
            tree[pos] = "nclose 1 -1 -1 - 2 1 -1 -1 -";
            tree[pos + 3] = "nclose 2 -1 -1 - 33 2 -1 -1 -";
            tree[pos + 5] = "22 1 -1 -1 -";
        }
        let attrs = vec![""; text.len()].join("\n");
        let input = format!("{text}\0{}\0{attrs}\0", tree.join("\n"));
        let mut output = Vec::new();
        literal_groups(
            &input,
            ["2", "4", "33", "22", "24", "7", "29"],
            "default",
            false,
            false,
            &mut output,
        )
        .unwrap();
        let result = String::from_utf8(output).unwrap();
        assert!(result.starts_with("full\n"));
        assert!(result.lines().any(|line| line.starts_with("} 5 } 1 8 ")));
        assert!(result.lines().any(|line| line.starts_with("[[ 5 - 4 11 ")));
        assert!(result
            .lines()
            .any(|line| line.starts_with("function 0 . 6 13 ")));
    }

    #[test]
    fn literal_lists_keep_the_original_roots_and_source_boundaries() {
        let (roots, marks) = compound_path("x/a:{next},y//b").unwrap();
        assert_eq!(roots, [(0, 1), (4, 6), (11, 1)]);
        assert_eq!(marks, [0, 2, 4, 11, 13, 14]);
        for word in ["/absolute:a", "x:/absolute", "x/{1..3}:part", "{a,b}/c,d", "'x:y'", "$x:y", "http://h"] {
            assert!(compound_path(word).is_none(), "{word}");
        }
    }

    #[test]
    fn filename_operands_exclude_expansions_and_component_paths() {
        assert_eq!(filename_operand("README.md"), Some("README.md"));
        assert_eq!(filename_operand("'$word,你好'"), Some("$word,你好"));
        for word in ["a:b", "-x", "a/b", "'a/b'", "'a''b'", "$name", "a*"] {
            assert!(filename_operand(word).is_none(), "{word}");
        }
    }

    #[test]
    fn indexes_the_first_forward_witness_and_ignores_same_cell_links() {
        // End 4's inner node visits 2 as a child before its own previous
        // link to 2 and the outer node's link to 2. End 6 cannot override it.
        // The inner node at 6 supplies the first link from 3.
        let tree = "2 1 -1 -1 -\n2 1 -1 -1 -\n2 1 -1 -1 -\n2 1 0 2 - n 1 2 2 -\n\n2 2 0 4 - n 1 -1 3 -\n4 1 -1 3 -";
        let mut output = Vec::new();
        node_links(tree, 7, &mut output).unwrap();
        assert_eq!(output, b"7 6 4 3 2 1 \n3:6:5 4:7:0 \n");
    }

    #[test]
    fn rejects_truncated_or_non_numeric_tree_links() {
        assert!(node_links("2 1 -1 -1 -", 2, &mut Vec::new()).is_err());
        assert!(node_links("2 1 -1 -", 1, &mut Vec::new()).is_err());
        assert!(node_links("2 1 bad -1 -", 1, &mut Vec::new()).is_err());
    }

    #[test]
    fn paints_flat_word_runs_and_keeps_default_cells_empty() {
        let mut output = Vec::new();
        let tree = "\n\n2 3 -1 -1 m1:7,$:d\n\n4 1 -1 2 8";
        word_table(tree, 5, 3..=5, 0..5, &mut output).unwrap();
        assert_eq!(output, b"7\n\n\n\n8\n");
        let mut clipped = Vec::new();
        word_table(tree, 5, 3..=5, 2..5, &mut clipped).unwrap();
        assert_eq!(clipped, b"7\n\n8\n");
    }

    #[test]
    fn nested_words_clear_or_override_parent_color() {
        let tree = "\n2 2 -1 -1 d\n\n2 4 0 -1 3 4 1 -1 2 8";
        let mut output = Vec::new();
        word_table(tree, 4, 2..=4, 0..4, &mut output).unwrap();
        assert_eq!(output, b"\n\n3\n8\n");
    }

    #[test]
    fn error_colors_override_words_then_lexical_attributes() {
        let mut output = Vec::new();
        transitions("0 3 3 0\n 7 7 \n  9 \n", 4, "0", false, &mut output).unwrap();
        assert_eq!(output, b"1 7\n2 9\n3 0\n");
    }

    #[test]
    fn packed_transitions_keep_first_use_order_and_glyph_boundaries() {
        let attrs = ["8", "4"].repeat(64).join(" ");
        let empty = " ".repeat(127);
        let mut plan = Vec::new();
        transitions(&format!("{attrs}\n{empty}\n{empty}\n"), 128, "0", true, &mut plan).unwrap();
        let plan = String::from_utf8(plan).unwrap();
        let (palette, positions) = plan.split_once('\n').unwrap();
        assert_eq!(palette, "styles 8 4");
        let glyphs = ["界", "\n"].repeat(64).join("\x1f");
        let mut output = Vec::new();
        paint(&format!("{positions}\0{glyphs}"), 128, &["A".into(), "B".into()], &mut output).unwrap();
        let mut expected = "A界\0B\n\0".repeat(64);
        expected.push_str("end-paint\0");
        assert_eq!(output, expected.as_bytes());
        assert!(paint("0 0\0a\x1fb", 1, &["A".into()], &mut Vec::new()).is_err());
    }
}
