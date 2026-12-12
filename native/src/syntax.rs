use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};

const MIN_BATCH: usize = 256;

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "unsupported syntax batch")
}

fn num(s: &str) -> io::Result<isize> {
    s.parse().map_err(|_| invalid())
}

// mapfile reads one NUL-delimited element per character. Empty cells in
// ble.sh's tables are significant for later incremental edits.
#[derive(Default)]
struct Table {
    data: Vec<u8>,
    next: usize,
}

impl Table {
    fn push(&mut self, index: usize, value: impl fmt::Display) {
        self.data.resize(self.data.len() + index - self.next, 0);
        write!(self.data, "{value}\0").unwrap();
        self.next = index + 1;
    }

    fn output(mut self, size: usize, out: &mut impl Write) -> io::Result<()> {
        self.data.resize(self.data.len() + size - self.next, 0);
        out.write_all(&self.data)
    }
}

fn distance(i: isize, position: isize) -> isize {
    if position < 0 {
        position
    } else {
        i - position
    }
}

struct Batch {
    stat: Table,
    tree: Table,
    attr: Table,
    start: isize,
    size: usize,
    limit: usize,
    ctx: isize,
    child: isize,
    look: isize,
    first_word: isize,
    last_word: isize,
}

impl Batch {
    fn pos(&self) -> isize {
        self.start + self.size as isize
    }

    fn stat(&mut self, nest: isize, prev: isize, param: &str) {
        let i = self.pos();
        self.look = self.look.max(i + 1);
        self.stat.push(
            self.size,
            format_args!(
                "{} -1 -1 {} {} {} {} {}",
                self.ctx,
                distance(i, nest),
                distance(i, self.child),
                distance(i, prev),
                param,
                self.look - i
            ),
        );
    }

    // Return a prefix ending at a restart point. The existing parser resumes
    // at the first unsupported construct, with the same tree and lookahead.
    fn simple(&mut self, text: &str, args: &[&str]) -> io::Result<()> {
        let [nest, prev, cmdx, cmdx1, cmdi, argx, argi, del, qdel, quot, comment, specials, dspecials, reserved, aliases @ ..] =
            args
        else {
            return Err(invalid());
        };
        let (nest, prev) = (num(nest)?, num(prev)?);
        let (cmdx, cmdi, argx, argi) = (num(cmdx)?, num(cmdi)?, num(argx)?, num(argi)?);
        let (cmdx1, del) = (num(cmdx1)?, num(del)?);
        let (qdel, quot, comment) = (num(qdel)?, num(quot)?, num(comment)?);
        let mut rest = text;
        while !rest.is_empty() {
            let space = |c| matches!(c, ' ' | '\t' | '\n');
            let n = rest.find(|c| !space(c)).unwrap_or(rest.len());
            if n > 0 {
                if self.size + n > self.limit {
                    break;
                }
                self.stat(nest, prev, "none");
                if self.ctx == argx && rest[..n].contains('\n') {
                    self.ctx = cmdx;
                }
                self.attr.push(self.size, self.ctx);
                self.size += n;
                rest = &rest[n..];
                continue;
            }
            if rest.starts_with('#') && comment >= 0 {
                let n = rest.find('\n').unwrap_or(rest.len());
                let len = rest[..n].chars().count();
                if self.size + len > self.limit {
                    break;
                }
                self.stat(nest, prev, "none");
                self.attr.push(self.size, comment);
                self.size += len;
                rest = &rest[n..];
                continue;
            }

            let operator = |c| matches!(c, ';' | '|' | '&');
            if rest.starts_with(operator) {
                if self.ctx != argx
                    || rest.starts_with(";;")
                    || rest.starts_with(";&")
                    || rest.starts_with("&>")
                {
                    break;
                }
                let op = ["&&", "||", "|&"]
                    .into_iter()
                    .find(|op| rest.starts_with(op))
                    .unwrap_or(&rest[..1]);
                if self.size + op.len() > self.limit {
                    break;
                }
                self.stat(nest, prev, "none");
                self.attr.push(self.size, del);
                self.ctx = if matches!(op, ";" | "&") { cmdx } else { cmdx1 };
                self.size += op.len();
                rest = &rest[op.len()..];
                continue;
            }

            let Some((word, tail, quoted)) = literal_word(rest, specials, dspecials) else {
                break;
            };
            let word_type = if self.ctx != argx {
                if word.starts_with('}')
                    || reserved.split_ascii_whitespace().any(|w| w == word)
                    || aliases.contains(&word)
                {
                    break;
                }
                // An opening parenthesis after horizontal space can turn the
                // command into a function definition and change this node.
                if tail.trim_start_matches([' ', '\t']).starts_with('(') {
                    break;
                }
                cmdi
            } else {
                argi
            };
            let len = word.chars().count();
            if self.size + len > self.limit {
                break;
            }
            self.stat(nest, prev, "none");
            if quoted {
                self.attr.push(self.size, qdel);
                if len > 2 {
                    self.attr.push(self.size + 1, quot);
                }
                self.attr.push(self.size + len - 1, qdel);
            } else {
                self.attr.push(self.size, word_type);
                // Colons are separate lexer steps (they can introduce tilde
                // expansion in assignments). Here each colon is literal.
                if word.contains(':') {
                    let mut after_colon = false;
                    for (k, c) in word.chars().enumerate() {
                        if k > 0 && (after_colon || c == ':') {
                            self.word_stat(k, word_type, nest);
                            self.attr.push(self.size + k, word_type);
                        }
                        after_colon = c == ':';
                    }
                }
            }
            self.size += len;
            let end = self.pos();
            self.tree.push(
                self.size - 1,
                format_args!("{word_type} {len} -1 {} - ", distance(end, self.child)),
            );
            if self.first_word < 0 {
                self.first_word = end;
            }
            self.last_word = end;
            self.child = end;
            if word_type == cmdi {
                let spaces = tail.len() - tail.trim_start_matches([' ', '\t']).len();
                self.look = self.look.max(end + spaces as isize + 1);
            }
            self.ctx = argx;
            rest = tail;
        }
        Ok(())
    }

    // Inside an unfinished word Bash stores its outer context and sibling.
    fn word_stat(&mut self, offset: usize, word_type: isize, nest: isize) {
        let i = self.pos() + offset as isize;
        self.look = self.look.max(i + 1);
        self.stat.push(
            self.size + offset,
            format_args!(
                "{word_type} {offset} {} {} -1 {} none {}",
                self.ctx,
                distance(i, nest),
                distance(i, self.child),
                self.look - i
            ),
        );
    }

    // A shell-quoted script can contain many adjacent literal pieces. They
    // share one argument node but each opening quote is a parser restart.
    fn quoted_argument(&mut self, text: &str, args: &[&str]) -> io::Result<()> {
        let [nest, prev, argi, qdel, quot, specials] = args else {
            return Err(invalid());
        };
        let (nest, prev, argi, qdel, quot) =
            (num(nest)?, num(prev)?, num(argi)?, num(qdel)?, num(quot)?);
        let mut rest = text;
        let mut offset = 0;
        self.stat(nest, prev, "none");
        while rest.starts_with(['\'', '"']) {
            let (part, tail) = literal_quote(rest, specials).ok_or_else(invalid)?;
            let len = part.chars().count();
            if offset + len > self.limit {
                return Err(invalid());
            }
            if offset > 0 {
                self.word_stat(offset, argi, nest);
            }
            self.attr.push(offset, qdel);
            if len > 2 {
                self.attr.push(offset + 1, quot);
            }
            offset += len;
            self.attr.push(offset - 1, qdel);
            rest = tail;
        }
        if offset == 0 || !(rest.is_empty() || rest.starts_with(word_boundary)) {
            return Err(invalid());
        }
        self.size = offset;
        let end = self.pos();
        self.tree.push(
            offset - 1,
            format_args!("{argi} {offset} -1 {} - ", distance(end, self.child)),
        );
        self.first_word = end;
        self.last_word = end;
        self.child = end;
        Ok(())
    }
}

/// Split off one closed quoted piece with no expansion or escape handling.
fn literal_quote<'a>(text: &'a str, specials: &str) -> Option<(&'a str, &'a str)> {
    let q = text.as_bytes()[0] as char;
    let close = text[1..].find(q)? + 1;
    if q == '"' && text[1..close].contains(|c| specials.contains(c)) {
        return None;
    }
    Some(text.split_at(close + 1))
}

fn word_boundary(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | ';' | '|' | '&')
}

// Recognize whole literal words only. Expansions, incomplete quotes and
// compound words resume in Bash at the original start, before any mutation.
fn literal_word<'a>(
    text: &'a str,
    specials: &str,
    double_quote_specials: &str,
) -> Option<(&'a str, &'a str, bool)> {
    let quoted = text.starts_with(['\'', '"']);
    let end = if quoted {
        let (part, tail) = literal_quote(text, double_quote_specials)?;
        if !tail.is_empty() && !tail.starts_with(word_boundary) {
            return None;
        }
        part.len()
    } else {
        let end = text.find(word_boundary).unwrap_or(text.len());
        if text[..end].contains(|c| (c != ':' && specials.contains(c)) || c == '=' || c == '+') {
            return None;
        }
        end
    };
    let (word, tail) = text.split_at(end);
    Some((word, tail, quoted))
}

// Locate the escapes that receive their own attribute and restart record.
// For an unquoted heredoc, a backslash before an ordinary character belongs
// to the surrounding plain run. Shell expansions and continuations stay live.
fn heredoc_escapes(line: &str, specials: &str, escapes: &mut Vec<usize>) -> bool {
    if !matches!(specials, "\\$`\n" | "\\$`\n!") {
        return false;
    }
    let mut chars = line.chars().enumerate();
    while let Some((offset, c)) = chars.next() {
        if c == '\\' {
            let Some((_, next)) = chars.next() else {
                return false;
            };
            if matches!(next, '\\' | '$' | '`') {
                escapes.push(offset);
            }
        } else if specials.contains(c) {
            return false;
        }
    }
    true
}

fn heredoc(
    batch: &mut Batch,
    text: &str,
    args: &[&str],
    escape_colors: Option<(isize, isize)>,
) -> io::Result<()> {
    let [nest, prev, param, delimiter, specials] = args else {
        return Err(invalid());
    };
    let (nest, prev) = (num(nest)?, num(prev)?);
    let quoted = param.as_bytes().get(1) == Some(&b'Q');
    let indented = param.starts_with('I');
    let mut escapes = Vec::new();
    let line_ctx = batch.ctx;
    let (inner_ctx, escape_attr) = escape_colors.unwrap_or((line_ctx, line_ctx));
    let mut ended = false;
    for span in text.split_inclusive('\n') {
        let Some(line) = span.strip_suffix('\n') else {
            break;
        };
        let compare = if indented {
            line.trim_start_matches('\t')
        } else {
            line
        };
        let len = span.chars().count();
        if compare == *delimiter {
            ended = batch.size + len <= batch.limit;
            break;
        }
        if batch.size + len > batch.limit {
            break;
        }
        escapes.clear();
        if !quoted
            && line.contains(|c| specials.contains(c))
            && !(escape_colors.is_some() && heredoc_escapes(line, specials, &mut escapes))
        {
            break;
        }
        let mut offset = 0;
        for &at in &escapes {
            if offset < at {
                batch.stat(nest, prev, param);
                batch.attr.push(batch.size, line_ctx);
                batch.size += at - offset;
                batch.ctx = inner_ctx;
            }
            batch.stat(nest, prev, param);
            batch.attr.push(batch.size, escape_attr);
            batch.size += 2;
            batch.ctx = inner_ctx;
            offset = at + 2;
        }
        // The remaining plain run always includes the newline.
        batch.stat(nest, prev, param);
        batch.attr.push(batch.size, line_ctx);
        batch.size += len - offset;
        batch.ctx = line_ctx;
    }
    // Let Bash consume the delimiter and publish its live regex captures.
    // An incomplete document or dirty range retains its ordinary parser.
    if escape_colors.is_some() && !ended {
        return Err(invalid());
    }
    Ok(())
}

// Return byte and character lengths of one plain run or backslash escape
// inside a double quote. Expansion and closing delimiters end the run.
fn quoted_run(mut chars: impl Iterator<Item = char>, specials: &str) -> Option<(usize, usize, bool)> {
    let first = chars.next()?;
    if first == '\\' {
        let c = chars.next()?;
        return Some((1 + c.len_utf8(), 2, matches!(c, '\\' | '`' | '$' | '\n' | '"')));
    }
    if specials.contains(first) {
        return None;
    }
    let mut bytes = first.len_utf8();
    let mut length = 1;
    for c in chars.take_while(|&c| !specials.contains(c)) {
        bytes += c.len_utf8();
        length += 1;
    }
    Some((bytes, length, false))
}

// Bash has already opened the double quote. Record a restart point at each
// escape or run of ordinary characters, leaving the next expansion or closing
// delimiter for its live context handler.
fn quoted(batch: &mut Batch, text: &str, args: &[&str]) -> io::Result<()> {
    let [nest, prev, escape, specials] = args else {
        return Err(invalid());
    };
    let (nest, prev, escape) = (num(nest)?, num(prev)?, num(escape)?);
    // Other history characters may change the meaning of a bracket class.
    if !matches!(*specials, "$\"`\\" | "$\"`\\!") {
        return Err(invalid());
    }
    let mut rest = text;
    while !rest.is_empty() {
        let Some((bytes, len, escaped)) = quoted_run(rest.chars(), specials) else { break; };
        let attr = if escaped { escape } else { batch.ctx };
        if batch.size + len > batch.limit {
            break;
        }
        batch.stat(nest, prev, "none");
        batch.attr.push(batch.size, attr);
        batch.size += len;
        rest = &rest[bytes..];
    }
    Ok(())
}

// A lexical hint describes one possible step. The same character can open
// a comment, be quoted or be literal here-document data. Bash selects a
// hint using the real parser state at its original character position.
#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
enum Step {
    Space = b's',
    Newline = b'n',
    Comment = b'c',
    Word = b'w',
    Assignment = b'a',
    Parameter = b'v',
    BracedParameter = b'r',
    SingleQuoted = b'q',
    DoubleQuoted = b'j',
    OpenDoubleQuote = b'o',
    OpenCompound = b'b',
    CloseCompound = b'd',
    CloseParameter = b'z',
    Pipeline = b'p',
    Separator = b'e',
}

fn parameter(chars: &[char], i: usize) -> Option<(Step, usize)> {
    let braced = chars.get(i + 1) == Some(&'{');
    let begin = i + 1 + usize::from(braced);
    let &first = chars.get(begin)?;
    let end = if first.is_ascii_alphabetic() || first == '_' {
        let tail = &chars[begin + 1..];
        let n = tail
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .count();
        begin + 1 + n
    } else if !braced && "-*@#?$!0123456789".contains(first) {
        begin + 1
    } else {
        return None;
    };
    if braced && chars.get(end) == Some(&'[') {
        return None;
    }
    Some((
        if braced {
            Step::BracedParameter
        } else {
            Step::Parameter
        },
        end,
    ))
}

fn scan(
    text: &str,
    encoding: &str,
    specials: &str,
    quote_specials: &str,
    limit: usize,
) -> io::Result<(Vec<char>, Vec<(usize, Step, char, usize, usize)>)> {
    use Step::*;
    if encoding != "utf8" && !(encoding == "ascii" && text.is_ascii()) {
        return Err(invalid());
    }
    let chars: Vec<_> = text.chars().collect();
    if limit > chars.len() {
        return Err(invalid());
    }
    let boundary = |p| {
        matches!(
            chars.get(p),
            None | Some(' ' | '\t' | '\n' | ';' | '|' | '&')
        )
    };
    let space = |c| matches!(c, ' ' | '\t' | '\n');
    let plain =
        |c: char| (c.is_ascii_alphanumeric() || "_./-".contains(c)) && !specials.contains(c);

    // The next newline or quote is shared by every candidate to its left.
    // Looking them up during a reverse walk keeps comment-heavy and
    // incomplete quoted input linear. All indices are character offsets.
    let mut newline = chars.len();
    let mut single_quote = chars.len();
    let mut double_special = chars.len();
    let mut word_end = chars.len();
    let mut space_end = chars.len();
    let mut simple_run = vec![0u16; limit + 1];
    let mut hints = Vec::new();
    for i in (0..chars.len()).rev() {
        let c = chars[i];
        let mut look = 0;
        let step = match c {
            ' ' | '\t' | '\n' if i == 0 || !space(chars[i - 1]) => {
                let step = if c == '\n' || newline < space_end {
                    Newline
                } else {
                    Space
                };
                Some((step, space_end))
            }
            '#' if i == 0 || boundary(i - 1) => Some((Comment, newline)),
            '$' => parameter(&chars, i),
            '\'' if single_quote < chars.len() => Some((SingleQuoted, single_quote + 1)),
            '"' if chars.get(double_special) == Some(&'"') => {
                Some((DoubleQuoted, double_special + 1))
            }
            '"' => Some((OpenDoubleQuote, double_special)),
            '[' | ']' if chars.get(i + 1) == Some(&c) && boundary(i + 2) => Some((
                if c == '[' {
                    OpenCompound
                } else {
                    CloseCompound
                },
                i + 2,
            )),
            '{' | '}' if boundary(i + 1) => Some((
                if c == '{' {
                    OpenCompound
                } else {
                    CloseCompound
                },
                i + 1,
            )),
            '}' => Some((CloseParameter, i + 1)),
            ';' if matches!(chars.get(i + 1), Some(';' | '&')) => None,
            '&' if chars.get(i + 1) == Some(&'>') => None,
            ';' | '|' | '&' => {
                let pair = matches!(
                    (c, chars.get(i + 1)),
                    ('|', Some('|' | '&')) | ('&', Some('&'))
                );
                Some((
                    if pair || c == '|' {
                        Pipeline
                    } else {
                        Separator
                    },
                    i + 1 + usize::from(pair),
                ))
            }
            _ if plain(c) && (i == 0 || !plain(chars[i - 1])) => {
                if boundary(word_end) {
                    let spaces = chars[word_end..]
                        .iter()
                        .take_while(|c| matches!(c, ' ' | '\t'))
                        .count();
                    if chars.get(word_end + spaces) != Some(&'(') {
                        look = spaces + 1;
                    }
                    Some((Word, word_end))
                } else {
                    // check-variable-assignment in Bash handles the scope,
                    // tilde, and optional array list after this prefix.
                    let equal = word_end + usize::from(chars.get(word_end) == Some(&'+'));
                    let variable = (c.is_ascii_alphabetic() || c == '_')
                        && chars.get(equal) == Some(&'=')
                        && chars[i..word_end]
                            .iter()
                            .all(|c| c.is_ascii_alphanumeric() || *c == '_');
                    variable.then_some((Assignment, equal + 1))
                }
            }
            _ => None,
        };
        if !plain(c) {
            word_end = i;
        }
        if !space(c) {
            space_end = i;
        }
        if c == '\n' {
            newline = i;
        }
        if c == '\'' {
            single_quote = i;
        }
        if quote_specials.contains(c) {
            double_special = i;
        }
        let Some((kind, end)) = step else { continue };
        if end > limit {
            continue;
        }

        // An uppercase tag is a scheduling hint for the existing contiguous
        // batch parser. It still validates its input and the live grammar.
        let len = end - i;
        let can_batch = matches!(
            kind,
            Space | Newline | Comment | Word | Pipeline | Separator
        ) || (matches!(kind, SingleQuoted | DoubleQuoted) && boundary(end));
        let mut tag = char::from(kind as u8);
        if can_batch {
            simple_run[i] = (len + usize::from(simple_run[end])).min(MIN_BATCH) as u16;
            if usize::from(simple_run[i]) == MIN_BATCH {
                tag = tag.to_ascii_uppercase();
            }
        }
        hints.push((i, kind, tag, len, look));
    }
    Ok((chars, hints))
}

fn write_hints(
    hints: &[(usize, Step, char, usize, usize)],
    limit: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut table = Table::default();
    for &(i, kind, tag, len, look) in hints.iter().rev() {
        if kind == Step::Word {
            table.push(i, format_args!("{tag}{len}:{look}"));
        } else {
            table.push(i, format_args!("{tag}{len}"));
        }
    }
    table.output(limit, out)?;
    out.write_all(b"end-lex-v1\0")
}

fn lex(
    text: &str,
    encoding: &str,
    specials: &str,
    quote_specials: &str,
    limit: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let (_, hints) = scan(text, encoding, specials, quote_specials, limit)?;
    write_hints(&hints, limit, out)
}

mod templates;

pub fn run(args: &[OsString]) -> io::Result<()> {
    let args: Vec<&str> = args
        .iter()
        .map(|s| s.to_str().ok_or_else(invalid))
        .collect::<io::Result<_>>()?;
    if let ["quoted-frame", rest @ ..] = args.as_slice() {
        return templates::argument_frame(rest);
    }
    if let ["indexed", rest @ ..] = args.as_slice() {
        return templates::index_frame(rest);
    }
    if let ["templates", rest @ ..] = args.as_slice() {
        return templates::plan(rest);
    }
    if let ["lex", encoding, specials, quoted, limit] = args.as_slice() {
        let mut text = String::new();
        io::stdin().lock().read_to_string(&mut text)?;
        let mut out = io::BufWriter::new(io::stdout().lock());
        let limit = limit.parse().map_err(|_| invalid())?;
        lex(&text, encoding, specials, quoted, limit, &mut out)?;
        return out.flush();
    }
    let [op, encoding, start, limit, ctx, child, look, mode_args @ ..] = args.as_slice() else {
        return Err(invalid());
    };
    let mut text = String::new();
    io::stdin().lock().read_to_string(&mut text)?;
    if !matches!(*encoding, "ascii" | "utf8") || (*encoding == "ascii" && !text.is_ascii()) {
        return Err(invalid());
    }
    let mut batch = Batch {
        stat: Table::default(),
        tree: Table::default(),
        attr: Table::default(),
        start: num(start)?,
        size: 0,
        limit: limit.parse().map_err(|_| invalid())?,
        ctx: num(ctx)?,
        child: num(child)?,
        look: num(look)?,
        first_word: -1,
        last_word: -1,
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    match *op {
        "simple" => batch.simple(&text, mode_args)?,
        "quoted-argument" => batch.quoted_argument(&text, mode_args)?,
        "heredoc" => heredoc(&mut batch, &text, mode_args, None)?,
        "heredoc-escapes" => {
            let [inner, escape, rest @ ..] = mode_args else {
                return Err(invalid());
            };
            heredoc(&mut batch, &text, rest, Some((num(inner)?, num(escape)?)))?
        }
        "quoted" => quoted(&mut batch, &text, mode_args)?,
        _ => return Err(invalid()),
    }
    if batch.size < MIN_BATCH {
        return Err(invalid());
    }
    writeln!(
        out,
        "syntax-v1 {} {} {} {} {} {}",
        batch.size, batch.ctx, batch.child, batch.look, batch.first_word, batch.last_word
    )?;
    batch.stat.output(batch.size, &mut out)?;
    batch.tree.output(batch.size, &mut out)?;
    batch.attr.output(batch.size, &mut out)?;
    writeln!(out, "end-syntax-v1")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_hints_use_character_positions_and_respect_the_dirty_end() {
        let text = "界 \"a$x\" ${arr[0]} x=ok #続\nnext()";
        let chars: Vec<_> = text.chars().collect();
        let limit = chars.iter().position(|c| *c == '続').unwrap();
        let mut bytes = Vec::new();
        lex(text, "utf8", "", "$`\\\"", limit, &mut bytes).unwrap();
        let hints: Vec<_> = bytes.split(|&c| c == 0).collect();
        assert_eq!(hints.len(), limit + 2);
        assert_eq!(hints[2], b"o2");
        assert_eq!(hints[4], b"v2");
        assert!(hints[8].is_empty()); // A subscript needs the full parameter grammar.
        assert_eq!(hints[18], b"a2");
        assert!(hints[limit - 1].is_empty()); // A comment crosses the dirty end.
        assert_eq!(hints[limit], b"end-lex-v1");
    }

    #[test]
    fn quoted_words_require_a_real_boundary() {
        let special = "$`\\\"";
        assert_eq!(
            literal_word("'two words'|next", special, special),
            Some(("'two words'", "|next", true))
        );
        assert_eq!(literal_word("\"two words\"suffix", special, special), None);
        assert_eq!(literal_word("\"$variable\"", special, special), None);
        assert_eq!(literal_word("'no end", special, special), None);
    }
}
