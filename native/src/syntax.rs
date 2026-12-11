use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};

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
                            let i = self.pos() + k as isize;
                            self.look = self.look.max(i + 1);
                            self.stat.push(
                                self.size + k,
                                format_args!(
                                    "{word_type} {k} {} {} -1 {} none {}",
                                    self.ctx,
                                    distance(i, nest),
                                    distance(i, self.child),
                                    self.look - i
                                ),
                            );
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
}

// Recognize whole literal words only. Expansions, incomplete quotes and
// compound words resume in Bash at the original start, before any mutation.
fn literal_word<'a>(
    text: &'a str,
    specials: &str,
    double_quote_specials: &str,
) -> Option<(&'a str, &'a str, bool)> {
    let delimiter = |c| matches!(c, ' ' | '\t' | '\n' | ';' | '|' | '&');
    let quoted = text.starts_with(['\'', '"']);
    let end = if quoted {
        let q = text.as_bytes()[0] as char;
        let close = text[1..].find(q)? + 1;
        if q == '"' && text[1..close].contains(|c| double_quote_specials.contains(c)) {
            return None;
        }
        let tail = &text[close + 1..];
        if !tail.is_empty() && !tail.starts_with(delimiter) {
            return None;
        }
        close + 1
    } else {
        let end = text.find(delimiter).unwrap_or(text.len());
        if text[..end].contains(|c| (c != ':' && specials.contains(c)) || c == '=' || c == '+') {
            return None;
        }
        end
    };
    let (word, tail) = text.split_at(end);
    Some((word, tail, quoted))
}

fn heredoc(batch: &mut Batch, text: &str, args: &[&str]) -> io::Result<()> {
    let [nest, prev, param, delimiter, specials] = args else {
        return Err(invalid());
    };
    let (nest, prev) = (num(nest)?, num(prev)?);
    let quoted = param.as_bytes().get(1) == Some(&b'Q');
    let indented = param.starts_with('I');
    for span in text.split_inclusive('\n') {
        let Some(line) = span.strip_suffix('\n') else {
            break;
        };
        let compare = if indented {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if compare == *delimiter || (!quoted && line.contains(|c| specials.contains(c))) {
            break;
        }
        let len = span.chars().count();
        if batch.size + len > batch.limit {
            break;
        }
        batch.stat(nest, prev, param);
        batch.attr.push(batch.size, batch.ctx);
        batch.size += len;
    }
    Ok(())
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let args: Vec<&str> = args
        .iter()
        .map(|s| s.to_str().ok_or_else(invalid))
        .collect::<io::Result<_>>()?;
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
        "heredoc" => heredoc(&mut batch, &text, mode_args)?,
        _ => return Err(invalid()),
    }
    if batch.size < 256 {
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
