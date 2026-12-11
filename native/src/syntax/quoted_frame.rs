//! Parse a single literal argument in the live ARGX state. A double quote
//! only needs a nested tree node when its body contains a special character.
use super::*;

const DOUBLE_SPECIALS: &str = "$\"`\\!";
const SMALL_FRAME: usize = 8192;
const MIN_LARGE_JOINS: usize = 8;
const RESTARTS_PER_JOIN: usize = 1024;

fn parse_argument(
    db: &mut Store,
    chars: &[char],
    base: usize,
    cur: &mut State,
    limit: usize,
) -> Option<usize> {
    let available = &chars[..limit.min(chars.len())];
    let mut joins = 0;
    loop {
        let rest = available.get(cur.i - base..)?;
        let first = *rest.first()?;
        cur.record(db);
        if cur.ctx == CTX_QUOT {
            if first == '"' {
                db.put(2, cur.i, ATTR_QDEL);
                cur.i += 1;
                cur.pop_nest(db)?;
            } else {
                let (_, len, escaped) = super::super::quoted_run(rest.iter().copied(), DOUBLE_SPECIALS)?;
                db.put(2, cur.i, if escaped { ATTR_QESC } else { CTX_QUOT });
                cur.i += len;
            }
        } else {
            cur.push_word();
            match first {
                '\'' => {
                    let len = 2 + rest[1..].iter().position(|&c| c == '\'')?;
                    quoted_word(db, cur, Hint { kind: b'j', len, look: 0 });
                }
                '$' if rest.get(1) == Some(&'\'') => ansi_quote(db, rest, cur)?,
                '"' => {
                    let plain = rest[1..].iter().take_while(|&&c| !DOUBLE_SPECIALS.contains(c)).count();
                    let (kind, len) = match rest.get(1 + plain)? {
                        '"' => (b'q', plain + 2),
                        '\\' => (b'o', plain + 1),
                        _ => return None,
                    };
                    quoted_word(db, cur, Hint { kind, len, look: 0 });
                }
                _ => return None,
            }
        }
        let tail = &chars[cur.i - base..];
        if cur.ctx != CTX_QUOT {
            if tail.is_empty() || super::super::word_boundary(tail[0]) {
                return cur.endword(db, tail, &mut [-1, -1]).then_some(joins);
            }
            joins += 1;
        }
    }
}

pub(in super::super) fn argument_frame(args: &[&str]) -> io::Result<()> {
    let [encoding, start, limit, child, prev, look] = args else {
        return Err(err());
    };
    let start = number(start)?;
    let limit = number(limit)?;
    if limit > MAX_CHARS || start > i32::MAX as usize - limit - 1 || *prev != "-1" {
        return Err(err());
    }
    let mut text = String::new();
    io::stdin()
        .lock()
        .take((4 * (limit + 1) + 1) as u64)
        .read_to_string(&mut text)?;
    if !matches!(*encoding, "utf8" | "ascii") || (*encoding == "ascii" && !text.is_ascii()) {
        return Err(err());
    }
    let chars: Vec<_> = text.chars().collect();
    if chars.len() > limit + 1 {
        return Err(err());
    }
    // One long quoted run already batches escapes. Avoid building four
    // tables unless repeated joins can amortize their import into Bash.
    if limit > SMALL_FRAME {
        let possible_joins = chars
            .windows(2)
            .filter(|s| matches!(s[0], '"' | '\'') && matches!(s[1], '"' | '\'' | '$'))
            .count();
        let backslashes = text.bytes().filter(|&b| b == b'\\').count();
        // Very large sparse programs benefit from importing one frame. Keep
        // dense inputs on the existing escaped-run path before building rows.
        if limit > 65_536 && backslashes + possible_joins > 4096 {
            return Err(err());
        }
        if possible_joins < MIN_LARGE_JOINS || backslashes > possible_joins * RESTARTS_PER_JOIN {
            return Err(err());
        }
    }
    let mut cur = State {
        i: start,
        ctx: CTX_ARGX,
        wb: -1,
        wt: -1,
        nest: -1,
        child: child.parse().map_err(|_| err())?,
        prev: -1,
        look: look.parse().map_err(|_| err())?,
    };
    if !(-1..=start as i64).contains(&cur.child)
        || !(-1..=start as i64 + limit.max(SMALL_FRAME) as i64 + 1).contains(&cur.look)
    {
        return Err(err());
    }
    let mut db = Store::default();
    let joins = parse_argument(&mut db, &chars, start, &mut cur, limit).ok_or_else(err)?;
    if limit > SMALL_FRAME
        && (joins < MIN_LARGE_JOINS || db.rows[0].len() > joins * RESTARTS_PER_JOIN)
    {
        return Err(err());
    }
    if cur.i < start + 256 || cur.wb >= 0 || cur.nest >= 0 {
        return Err(err());
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    write_frame(&mut out, &db, start, cur, "", false, [cur.i as i64; 2])
}
