//! Plan a first page of single-cell file completions. The shell supplies
//! live colors after planning and retains ownership of its menu caches.
use std::io::{self, Write};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported file menu")
}

fn number(bytes: &[u8]) -> Option<usize> {
    if bytes.len() > 6
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

struct Item<'a> {
    name: &'a str,
    show: &'a str,
    packed_len: usize,
}

fn item(row: &[u8], prefix: usize) -> Option<Item<'_>> {
    let packed = std::str::from_utf8(row).ok()?;
    let (header, text) = packed.strip_prefix("file:")?.split_once(':')?;
    let mut fields = header.as_bytes().split(|&b| b == b',');
    let len = number(fields.next()?)?;
    let inserted = number(fields.next()?)?;
    let hidden = number(fields.next()?)?;
    if fields.next().is_some()
        || hidden != prefix
        || len <= hidden
        || !text.is_ascii()
        || text.len() != len + inserted
    {
        return None;
    }
    let name = text.get(..len)?;
    let show = name.get(hidden..)?;
    if !show
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./+-".contains(&b))
    {
        return None;
    }
    Some(Item {
        name,
        show,
        packed_len: row.len(),
    })
}

pub fn plan(input: &[u8], out: &mut impl Write) -> io::Result<()> {
    let mut rows = input
        .strip_suffix(&[0])
        .ok_or_else(unsupported)?
        .split(|&b| b == 0);
    let mut next = || rows.next().and_then(number).ok_or_else(unsupported);
    let cols = next()?;
    let lines = next()?;
    let mut cell = next()?.max(2);
    let max = next()?.min(cols);
    let prefix = next()?;
    let count = next()?;
    let nowrap = match rows.next() {
        Some(b"align-nowrap") => true,
        Some(b"align") => false,
        _ => return Err(unsupported()),
    };
    if cell > max || cols > 4096 || lines == 0 || lines > 4096 {
        return Err(unsupported());
    }

    let mut measured = Vec::new();
    let mut used = 0;
    let mut overflow = false;
    for row in rows {
        let entry = item(row, prefix).ok_or_else(unsupported)?;
        let request = entry.show.len() + 1;
        if request > max || measured.len() == 1024 {
            return Err(unsupported());
        }
        measured.push(entry);
        let width = cell.max(request);
        let per_line = cols / width;
        let column = used % per_line;
        if nowrap && column > 0 && column * width + request >= cols {
            used += per_line - column;
        }
        used += 1;
        if used > per_line * lines {
            // Bash caches the first rejected measurement, keeping the
            // previous cell width for the visible part of this page.
            overflow = true;
            break;
        }
        cell = width;
    }
    let visible = measured.len() - usize::from(overflow);
    if visible == 0 || measured.len() > count || (!overflow && measured.len() != count) {
        return Err(unsupported());
    }

    let per_line = cols / cell;
    write!(out, "file-menu-v1\0{visible}\0")?;
    let (mut x, mut y) = (0, 0);
    for (i, entry) in measured.iter().enumerate() {
        let w = entry.show.len();
        let len = entry.packed_len;
        write!(out, "{}\0{}\0{w}:{len},\0", entry.name, entry.show)?;
        if i < visible {
            let x0 = (i % per_line) * cell;
            x = x0 + w;
            y = i / per_line;
            write!(out, "{x0},{y},{x},{y},{len},\0")?;
            if i + 1 < visible {
                if (i + 1) % per_line == 0 {
                    out.write_all(b"\n")?;
                } else {
                    write!(out, "{:width$}", "", width = cell - w)?;
                }
            }
            out.write_all(&[0])?;
        } else {
            out.write_all(&[0, 0])?;
        }
    }
    write!(out, "{x}\0{y}\0end-file-menu-v1\0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(style: &str, names: &[&str]) -> io::Result<Vec<String>> {
        let mut input = format!("12\x001\x002\x0012\x002\x00{}\x00{style}\x00", names.len());
        for name in names {
            let len = name.len() + 2;
            input.push_str(&format!("file:{len},{len},2:d/{name}d/{name}\0"));
        }
        let mut out = Vec::new();
        plan(input.as_bytes(), &mut out)?;
        Ok(String::from_utf8(out)
            .unwrap()
            .split_terminator('\0')
            .map(str::to_owned)
            .collect())
    }

    #[test]
    fn rejected_wide_entry_does_not_reflow_the_previous_line() {
        let records = render("align", &["a", "bb", "longer", "z"]).unwrap();
        assert_eq!(
            records,
            [
                "file-menu-v1",
                "2",
                "d/a",
                "a",
                "1:17,",
                "0,0,1,0,17,",
                "  ",
                "d/bb",
                "bb",
                "2:19,",
                "3,0,5,0,19,",
                "",
                "d/longer",
                "longer",
                "6:27,",
                "",
                "",
                "5",
                "0",
                "end-file-menu-v1",
            ]
        );
    }

    #[test]
    fn nowrap_reserves_the_right_margin_at_exact_fit() {
        let names = ["abc", "def", "ghi"];
        assert_eq!(render("align", &names).unwrap()[1], "3");
        assert_eq!(render("align-nowrap", &names).unwrap()[1], "2");
    }

    #[test]
    fn unsupported_rows_invalidate_the_plan_before_output() {
        for name in ["", "foo bar", "a\nb", "路", "abcdefghijkl"] {
            assert!(render("align", &["plain", name]).is_err());
        }
        for row in [
            "file:3,3,2:d/a",
            "file:3,3,0:d/ad/a",
            "other:3,3,2:d/ad/a",
            "file:03,3,2:d/ad/a",
            "file:3,3,2:d/ad/aextra",
        ] {
            assert!(item(row.as_bytes(), 2).is_none());
        }
        let mut out = Vec::new();
        let request = b"12\x001\x002\x0012\x002\x002\0align\0file:3,3,2:d/ad/a\0";
        assert!(plan(request, &mut out).is_err());
        assert!(out.is_empty());
    }
}
