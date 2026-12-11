use std::collections::{BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "unsupported text layout")
}

fn number(arg: &OsStr) -> io::Result<usize> {
    arg.to_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)
}

// Bash supplies widths from its own character tables and user configuration.
// Bound the setup cost on input that will ultimately need the Bash fallback.
fn alphabet(text: &str, output: &mut impl Write) -> io::Result<()> {
    let mut codes = BTreeSet::new();
    for c in text.chars() {
        if !c.is_ascii() {
            codes.insert(c);
            if codes.len() > 2048 {
                return Err(invalid());
            }
        } else if c.is_ascii_control() && !matches!(c, '\t' | '\n') {
            return Err(invalid());
        }
    }
    for c in codes {
        writeln!(output, "{}", u32::from(c))?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Metric {
    Base(usize),
    Pictograph(usize),
    Regional(usize),
    Extend,
    Joiner,
    Variation(Option<usize>),
}

// The Bash textmap treats an ASCII base separately from its combining marks.
// Other bases carry the complete grapheme in their first display cell. The
// plain highlighting layer always keeps one glyph per input character.
fn grapheme<'a>(
    text: &'a str,
    base: char,
    metrics: &HashMap<char, Metric>,
    join_emoji: bool,
) -> io::Result<(usize, &'a str)> {
    let metric = if base.is_ascii_graphic() || base == ' ' {
        Metric::Base(1)
    } else {
        *metrics.get(&base).ok_or_else(invalid)?
    };
    let base_width = match metric {
        Metric::Base(w) | Metric::Pictograph(w) | Metric::Regional(w) => w,
        _ => return Err(invalid()), // a leading mark may need a dotted-circle glyph
    };
    let mut width = base_width;
    let mut bytes = base.len_utf8();
    // GB12/13 pair immediate regional indicators from the start of a run.
    let mut adjacent_regional = matches!(metric, Metric::Regional(_));
    let mut after_joiner = false;
    if !metrics.is_empty() {
        for next in text[bytes..].chars() {
            match metrics.get(&next) {
                Some(Metric::Regional(_)) if adjacent_regional => (),
                Some(Metric::Variation(presentation)) => {
                    // The ASCII fast path only extends the glyph; its width stays one.
                    if !base.is_ascii() {
                        width = presentation.unwrap_or(base_width);
                    }
                    after_joiner = false;
                }
                Some(Metric::Extend) => after_joiner = false,
                Some(Metric::Joiner) if !base.is_ascii() => after_joiner = true,
                Some(Metric::Pictograph(_))
                    if join_emoji && after_joiner && matches!(metric, Metric::Pictograph(_)) =>
                {
                    after_joiner = false
                }
                _ => break,
            }
            adjacent_regional = false;
            bytes += next.len_utf8();
        }
    }
    Ok((width, &text[..bytes]))
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    let args = if args.first().is_some_and(|arg| arg == "--here-string") {
        // Bash appends one LF to the input supplied by a here-string.
        if text.pop() != Some('\n') {
            return Err(invalid());
        }
        &args[1..]
    } else {
        args
    };
    let mut output = io::BufWriter::new(io::stdout().lock());
    if args.len() == 1 && args[0] == "alphabet" {
        alphabet(&text, &mut output)?;
        return output.flush();
    }
    let [cols, x, y, xenl, tab, offset, newline, cr, erase1, width_args @ ..] = args else {
        return Err(invalid());
    };
    let cols = number(cols)?;
    let mut x = number(x)?;
    let mut y = number(y)?;
    let tab = number(tab)?;
    let offset = number(offset)?;
    let xenl = number(xenl)? != 0;
    let newline = newline.as_encoded_bytes();
    let cr = cr.as_encoded_bytes();
    let erase1 = erase1.as_encoded_bytes();
    if cols < 2 || x >= cols || cols > 65535 || !(1..=256).contains(&tab) {
        return Err(invalid());
    }
    if y.checked_add(text.len()).is_none() || offset.checked_add(text.len()).is_none() {
        return Err(invalid());
    }
    let mut widths = HashMap::new();
    let mut join_emoji = false;
    for arg in width_args {
        if arg == "zwj" {
            join_emoji = true;
            continue;
        }
        let (code, width) = arg
            .to_str()
            .and_then(|s| s.split_once(':'))
            .ok_or_else(invalid)?;
        let c = code
            .parse()
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(invalid)?;
        let width = match width {
            "1" => Metric::Base(1),
            "2" => Metric::Base(2),
            "p1" => Metric::Pictograph(1),
            "p2" => Metric::Pictograph(2),
            "r1" => Metric::Regional(1),
            "r2" => Metric::Regional(2),
            "e" => Metric::Extend,
            "j" => Metric::Joiner,
            "v" => Metric::Variation(None),
            "v1" => Metric::Variation(Some(1)),
            "v2" => Metric::Variation(Some(2)),
            _ => return Err(invalid()),
        };
        widths.insert(c, width);
    }

    // Position records, displayed glyphs, plain highlighting glyphs and
    // changed indices are contiguous sections for Bash's mapfile -d ''.
    let mut glyphs = Vec::new();
    let mut plain = Vec::new();
    let mut changes = Vec::new();
    let spaces = vec![b' '; tab];
    let mut size = 0;
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        let mut cluster = &rest[..c.len_utf8()];
        let mut changed = false;
        let mut wrapping = 0;
        match c {
            '\n' => {
                glyphs.extend_from_slice(newline);
                plain.extend_from_slice(newline);
                y += 1;
                x = 0;
            }
            '\t' => {
                plain.extend_from_slice(&spaces);
                if x + 1 >= cols {
                    glyphs.push(b' ');
                    if xenl {
                        glyphs.extend_from_slice(cr);
                        changed = true;
                    }
                    y += 1;
                    x = 0;
                } else {
                    let next = ((x / tab + 1) * tab).min(cols - 1);
                    let width = next - x;
                    glyphs.extend_from_slice(&spaces[..width]);
                    changed = width != tab;
                    x = next;
                }
            }
            _ => {
                let (width, grapheme_text) = grapheme(rest, c, &widths, join_emoji)?;
                cluster = grapheme_text;
                if x + width > cols {
                    // Width two at the last column: clear the spare cell, then wrap.
                    glyphs.extend_from_slice(erase1);
                    if xenl {
                        glyphs.extend_from_slice(cr);
                    }
                    y += 1;
                    x = 0;
                    changed = true;
                    wrapping = 1;
                }
                let base = &rest.as_bytes()[..c.len_utf8()];
                glyphs.extend_from_slice(if c.is_ascii() {
                    base
                } else {
                    cluster.as_bytes()
                });
                plain.extend_from_slice(base);
                x += width;
                if x == cols {
                    if xenl {
                        glyphs.extend_from_slice(cr);
                        changed = true;
                    }
                    y += 1;
                    x = 0;
                }
            }
        }
        write!(output, "{x} {y} {wrapping}\0")?;
        glyphs.push(0);
        plain.push(0);
        if changed {
            write!(changes, "{}\0", offset + size)?;
        }
        size += 1;
        for mark in cluster[c.len_utf8()..].chars() {
            write!(output, "{x} {y} 0\0")?;
            glyphs.push(0);
            let mut buf = [0; 4];
            plain.extend_from_slice(mark.encode_utf8(&mut buf).as_bytes());
            plain.push(0);
            size += 1;
        }
        rest = &rest[cluster.len()..];
    }
    output.write_all(&glyphs)?;
    output.write_all(&plain)?;
    output.write_all(&changes)?;
    write!(output, "layout-v1:{size}\0")?;
    output.flush()
}
