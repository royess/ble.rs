//! Shared command and indexed-assignment plans for the CLI and Bash adapter.
use super::tree_links;
use std::collections::BTreeMap;
use std::io::{self, Write};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported highlight table")
}

// Keep only one-row indexed literals whose bracket is their sole child. The
// shell consumes these records in its existing order and checks the live file.
fn indexed_basename<'a>(
    cells: &[&str],
    offsets: &[usize],
    text: &'a str,
    end: usize,
    length: &str,
    child_offset: &str,
) -> Option<(usize, &'a str)> {
    let len = length.parse::<usize>().ok()?;
    let start = end.checked_sub(len)?;
    let word = text.get(*offsets.get(start)?..*offsets.get(end)?)?;
    if word.len() > 128 || !word.is_ascii() {
        return None;
    }
    let (key, suffix) = word.strip_prefix('[')?.split_once(']')?;
    if key.is_empty()
        || !key.bytes().all(|c| c.is_ascii_digit())
        || suffix.len() != child_offset.parse::<usize>().ok()?
    {
        return None;
    }
    let rhs = suffix
        .strip_prefix("+=")
        .or_else(|| suffix.strip_prefix('='))?;
    let numeric = !rhs.is_empty() && rhs.bytes().all(|c| c.is_ascii_digit());
    let quoted = rhs
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .is_some_and(|s| {
            s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"?:,><=._+-".contains(&c))
        });
    if !numeric && !quoted {
        return None;
    }
    let close = start + key.len() + 1;
    let bracket: Vec<_> = cells.get(close)?.split_ascii_whitespace().collect();
    if !matches!(bracket.as_slice(), ["nd[", n, "-1", "-1", "-"] if n.parse::<usize>() == Ok(key.len() + 2)) {
        return None;
    }
    Some((word.len() - rhs.len(), word))
}

pub(crate) fn indexed_words(
    text: &str,
    cells: &[&str],
    size: usize,
    kind: &str,
    out: &mut impl Write,
) -> io::Result<bool> {
    let mut offsets: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
    if offsets.len() != size || cells.len() != size {
        return Err(unsupported());
    }
    offsets.push(text.len());
    let mut words = 0;
    let mut count = 0;
    for (i, cell) in cells.iter().enumerate().rev() {
        if cell.is_empty() {
            continue;
        }
        let row: Vec<_> = cell.split_ascii_whitespace().collect();
        match row.as_slice() {
            ["nd[", n, "-1", "-1", "-"] if n.parse::<usize>().is_ok() => write!(out, "s{n}")?,
            [k, length, child, _, "-"] if *k == kind => {
                if let Some((prefix, word)) = indexed_basename(cells, &offsets, text, i + 1, length, child) {
                    write!(out, "{prefix} {word}")?;
                    words += 1;
                } else {
                    out.write_all(b"-")?;
                }
            }
            _ => out.write_all(b"-")?,
        }
        out.write_all(&[0])?;
        count += 1;
    }
    if words < 16 {
        return Ok(false);
    }
    write!(out, "end {count}\0")?;
    Ok(true)
}

// The command arrays are snapshots of source boundaries. Word attributes stay
// in Bash and can change between visits.
pub(crate) fn command_data<'a>(
    text: &str,
    cells: impl Iterator<Item = &'a str>,
    size: usize,
    kinds: &[&str],
    out: &mut impl Write,
) -> io::Result<()> {
    let mut offsets: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
    if offsets.len() != size {
        return Err(unsupported());
    }
    offsets.push(text.len());
    let mut commands = Vec::new();
    let mut words = BTreeMap::new();
    let mut visits = Vec::new();
    let (_, links) = tree_links::scan_links(cells, size, |end, offset, node| {
        if node[4] == "-"
            && node[0].bytes().all(|c| c.is_ascii_digit())
            && visits.last() != Some(&end)
        {
            visits.push(end);
        }
        if kinds.contains(&node[0]) {
            let start = end.checked_sub(node[1].parse().map_err(|_| unsupported())?).ok_or_else(unsupported)?;
            let command = node[0] == kinds[0];
            let raw = &text[offsets[start]..offsets[end]];
            words.insert((end, offset), (raw, command, node[4] == "-"));
            if command {
                commands.push((end, offset));
            }
        }
        Ok(())
    })?;
    let successors: BTreeMap<_, _> = links
        .into_iter()
        .map(|(from, end, offset)| (from, (end, offset)))
        .collect();
    let mut refs = vec![None; size + 1];
    let mut groups = Vec::new();
    let mut copied = 0usize;
    let mut base = 0;
    for cmd in commands {
        let mut members = Vec::new();
        let mut at = cmd;
        let mut pending = false;
        loop {
            if let Some(&(raw, is_command, dirty)) = words.get(&at) {
                if is_command && at != cmd {
                    break;
                }
                members.push((at, raw));
                pending |= dirty;
            }
            if at.1 != 0 {
                break;
            }
            let Some(next) = successors.get(&at.0) else {
                break;
            };
            at = *next;
        }
        if !pending {
            continue;
        }
        // A nested command's text can contain all its descendants' text.
        // Bound the total size of the source slices copied back to Bash.
        copied += members.iter().map(|(_, raw)| raw.len()).sum::<usize>();
        if copied > text.len().saturating_mul(2) {
            return Err(unsupported());
        }
        // Bash uses its sibling walker for nonzero offsets in shared cells.
        for (index, &((end, offset), _)) in members.iter().enumerate() {
            if offset == 0 {
                refs[end] = Some((base, members.len(), index));
            }
        }
        base += members.len() + 1;
        groups.push(members);
    }
    // End positions are one-based. Slot zero holds the reverse traversal
    // of cells with pending numeric nodes, once per shared end position.
    for end in visits.into_iter().rev() {
        write!(out, "{end} ")?;
    }
    for r in refs {
        if let Some((base, count, index)) = r {
            write!(out, "{base} {count} {index}")?;
        }
        out.write_all(&[0])?;
    }
    for group in groups {
        for &((end, offset), _) in &group {
            write!(out, "{end}:{offset} ")?;
        }
        out.write_all(&[0])?;
        for (_, raw) in group {
            out.write_all(raw.as_bytes())?;
            out.write_all(&[0])?;
        }
    }
    write!(out, "end {base}\0")
}
