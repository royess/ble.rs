use std::collections::{BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "unsupported text layout")
}

fn number(arg: &OsStr) -> io::Result<usize> {
    arg.to_str().and_then(|s| s.parse().ok()).ok_or_else(invalid)
}

// Bash supplies widths from its own character tables and user configuration.
// Bound the setup cost on input that will ultimately need the Bash fallback.
fn alphabet(text: &str, output: &mut impl Write) -> io::Result<()> {
    let mut codes = BTreeSet::new();
    for c in text.chars() {
        if !c.is_ascii() {
            codes.insert(c);
            if codes.len() > 256 {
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

pub fn run(args: &[OsString]) -> io::Result<()> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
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
    for arg in width_args {
        let (code, width) = arg.to_str().and_then(|s| s.split_once(':')).ok_or_else(invalid)?;
        let c = code.parse().ok().and_then(char::from_u32).ok_or_else(invalid)?;
        let width = match width {
            "1" => 1,
            "2" => 2,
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
    for c in text.chars() {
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
                let width = if matches!(c, ' '..='~') {
                    1
                } else {
                    *widths.get(&c).ok_or_else(invalid)?
                };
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
                let mut utf8 = [0; 4];
                let bytes = c.encode_utf8(&mut utf8).as_bytes();
                glyphs.extend_from_slice(bytes);
                plain.extend_from_slice(bytes);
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
    }
    output.write_all(&glyphs)?;
    output.write_all(&plain)?;
    output.write_all(&changes)?;
    write!(output, "layout-v1:{size}\0")?;
    output.flush()
}
