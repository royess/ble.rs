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
