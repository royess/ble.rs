use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};

include!("syntax/batch.rs");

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
