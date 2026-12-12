//! Shared index for the command-line helper and the in-process Bash adapter.
use std::io::{self, Write};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported highlight table")
}

// Walk successors in the same order as the forward Bash scan. A child
// reference ends that scan without a sibling, even if a later edge matches.
pub(super) fn scan_links<'a>(
    cells: impl Iterator<Item = &'a str>,
    size: usize,
    mut visit: impl FnMut(usize, usize, &[&'a str]) -> io::Result<()>,
) -> io::Result<(Vec<usize>, Vec<(usize, usize, usize)>)> {
    let mut ends = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut links = Vec::new();
    let mut fields = Vec::new();
    let mut count: usize = 0;
    for cell in cells {
        count += 1;
        if count > size {
            return Err(unsupported());
        }
        if cell.is_empty() {
            continue;
        }
        ends.push(count);
        fields.clear();
        fields.extend(cell.split_ascii_whitespace());
        if fields.is_empty() || fields.len() % 5 != 0 {
            return Err(unsupported());
        }
        for (index, node) in fields.chunks_exact(5).enumerate().rev() {
            visit(count, index * 5, node)?;
            for (field, sibling) in [(node[2], false), (node[3], true)] {
                let distance: isize = field.parse().map_err(|_| unsupported())?;
                // The Bash scan starts at the next cell, skipping zero offsets.
                if distance > 0 {
                    if let Some(source) = count.checked_sub(distance as usize) {
                        if seen.insert(source) && sibling {
                            links.push((source, count, index * 5));
                        }
                    }
                }
            }
        }
    }
    if count != size {
        return Err(unsupported());
    }
    Ok((ends, links))
}

pub(super) fn node_links<'a>(
    cells: impl Iterator<Item = &'a str>,
    size: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let (ends, links) = scan_links(cells, size, |_, _, _| Ok(()))?;
    for end in ends.iter().rev() {
        write!(out, "{end} ")?;
    }
    writeln!(out)?;
    for (from, end, offset) in links {
        write!(out, "{from}:{end}:{offset} ")?;
    }
    writeln!(out)
}
