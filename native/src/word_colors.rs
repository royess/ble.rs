//! Word colors shared by the CLI and the Bash array adapter.
use std::io;
use std::ops::{Range, RangeInclusive};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported highlight table")
}

fn number(s: &str) -> io::Result<usize> {
    s.parse().map_err(|_| unsupported())
}

// The shell's word color is either a number, default ("d"), or a series of
// length:color runs prefixed with "m". "$" extends the final run to word end.
fn paint_word<'a>(colors: &mut [&'a str], attr: &'a str) -> io::Result<()> {
    if let Some(parts) = attr.strip_prefix('m') {
        let mut pos = 0usize;
        for part in parts.split(',') {
            if pos == colors.len() {
                break;
            }
            let (span, color) = part.split_once(':').ok_or_else(unsupported)?;
            let to = if span == "$" {
                colors.len()
            } else {
                pos.saturating_add(number(span)?).min(colors.len())
            };
            let run = &mut colors[pos..to];
            if color == "d" {
                run.fill("");
            } else if color.bytes().all(|b| b.is_ascii_digit()) {
                run.fill(color);
            } else {
                return Err(unsupported());
            }
            pos = to;
        }
    } else if attr == "d" {
        colors.fill("");
    } else if attr.bytes().all(|b| b.is_ascii_digit()) {
        colors.fill(attr);
    }
    Ok(())
}

struct Node<'a> {
    kind: &'a str,
    len: usize,
    child: isize,
    previous: isize,
    attr: &'a str,
}

fn node_at<'a>(cells: &[&'a str], end: usize, offset: usize) -> io::Result<Node<'a>> {
    let cell = cells
        .get(end.checked_sub(1).ok_or_else(unsupported)?)
        .ok_or_else(unsupported)?;
    let mut fields = cell.split_ascii_whitespace().skip(offset);
    Ok(Node {
        kind: fields.next().ok_or_else(unsupported)?,
        len: number(fields.next().ok_or_else(unsupported)?)?,
        child: fields
            .next()
            .ok_or_else(unsupported)?
            .parse()
            .map_err(|_| unsupported())?,
        previous: fields
            .next()
            .ok_or_else(unsupported)?
            .parse()
            .map_err(|_| unsupported())?,
        attr: fields.next().ok_or_else(unsupported)?,
    })
}

pub fn render<'a>(
    cells: &[&'a str],
    words: RangeInclusive<usize>,
    dirty: Range<usize>,
) -> io::Result<Vec<&'a str>> {
    let size = cells.len();
    if *words.end() > size || dirty.start > dirty.end || dirty.end > size {
        return Err(unsupported());
    }
    let limit = cells.iter().map(|s| s.len()).sum::<usize>() + size.saturating_sub(1);
    let mut colors = vec![""; size];
    let mut scan = *words.end();
    // Visit parents before children. A child's sibling link points to the
    // preceding node; the parent loop instead skips the whole word span.
    let mut pending = Vec::new();
    let mut visits = 0;
    while scan > 0 && scan >= *words.start() || !pending.is_empty() {
        let (end, offset, child) = if let Some((end, offset)) = pending.pop() {
            (end, offset, true)
        } else if cells[scan - 1].is_empty() {
            scan -= 1;
            continue;
        } else {
            (scan, 0, false)
        };
        let node = node_at(cells, end, offset)?;
        let begin = end.checked_sub(node.len).ok_or_else(unsupported)?;
        if !child {
            if begin == scan {
                return Err(unsupported());
            }
            scan = begin;
        }
        if node.kind.bytes().all(|b| b.is_ascii_digit()) {
            let first = begin.max(dirty.start);
            let last = end.min(dirty.end);
            if first < last {
                paint_word(&mut colors[first..last], node.attr)?;
            }
        }
        if child && node.previous >= 0 {
            let sibling = end
                .checked_sub(node.previous as usize)
                .ok_or_else(unsupported)?;
            if sibling >= end {
                return Err(unsupported());
            } else if sibling > 0 {
                pending.push((sibling, 0));
            }
        }
        if node.child >= 0 {
            let next = end
                .checked_sub(node.child as usize)
                .ok_or_else(unsupported)?;
            if next > 0 {
                pending.push((next, if next == end { offset + 5 } else { 0 }));
            }
        }
        visits += 1;
        if visits > limit {
            return Err(unsupported());
        }
    }
    Ok(colors)
}
