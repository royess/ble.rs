//! Dense positional and designated literals can occur at any array boundary. The
//! caller supplies the enclosing nest and sibling links. Consume only whole
//! ASCII entries with a proven delimiter, leaving every expansion to Bash.
use super::*;

fn spaces(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n')
}

struct Element {
    bracket: Option<usize>,
    value: usize,
    end: usize,
    quoted: bool,
}

fn element(text: &[u8], start: usize, limit: usize) -> Option<Element> {
    // A positional literal starts immediately; a designated literal has
    // an arithmetic subscript before the same RHS grammar.
    let mut j = start;
    let bracket = if text.get(j) == Some(&b'[') {
        j += 1;
        while text.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j == start + 1 || text.get(j) != Some(&b']') {
            return None;
        }
        let close = j;
        j += 1;
        if text.get(j) == Some(&b'+') {
            j += 1;
        }
        if text.get(j) != Some(&b'=') {
            return None;
        }
        j += 1;
        Some(close)
    } else {
        None
    };
    let value = j;
    let quoted = text.get(j) == Some(&b'\'');
    if quoted {
        j += 1;
        while let Some(&c) = text.get(j) {
            if !c.is_ascii() || c == b'\'' {
                break;
            }
            j += 1;
        }
        if text.get(j) != Some(&b'\'') {
            return None;
        }
        j += 1;
    } else {
        while let Some(c) = text.get(j) {
            if !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'/')) {
                break;
            }
            j += 1;
        }
    }
    if j == start || j > limit || !text.get(j).map_or(true, |&c| spaces(c) || c == b')') {
        return None;
    }
    Some(Element {
        bracket,
        value,
        end: j,
        quoted,
    })
}

fn record(cur: &mut State, db: &mut Store) {
    cur.look = cur.look.max(cur.i as i64 + 1);
    db.put(0, cur.i, cur.stat());
}

fn append(cur: &mut State, db: &mut Store, base: usize, entry: Element) -> Option<()> {
    record(cur, db);
    cur.push_word();
    if let Some(bracket) = entry.bracket {
        cur.ctx = CTX_VALR;
        cur.push_nest(db, CTX_EXPR, "d[");
        db.put(2, cur.i, CTX_EXPR);
        cur.i += 1;
        record(cur, db);
        db.put(2, cur.i, ATTR_VAR_NUMBER);
        cur.i = base + bracket;
        record(cur, db);
        db.put(2, cur.i, CTX_EXPR);
        cur.i += 1;
        cur.pop_nest(db)?;
        cur.i = base + entry.value;
        if entry.end != entry.value {
            record(cur, db);
        }
    }
    if entry.end != entry.value {
        if entry.quoted {
            quoted_word(
                db,
                cur,
                Hint {
                    kind: b'j',
                    len: entry.end - entry.value,
                    ..Hint::default()
                },
            );
        } else {
            db.put(2, cur.i, cur.ctx);
            cur.i = base + entry.end;
        }
    }
    cur.tree(db, cur.wt, cur.wb);
    cur.wb = -1;
    cur.wt = -1;
    cur.ctx = CTX_VALX;
    cur.child = cur.i as i64;
    cur.reset(db)
}

pub(in super::super) fn index_frame(args: &[&str]) -> io::Result<()> {
    let [start, limit, nest, child, prev, look, row] = args else {
        return Err(err());
    };
    let (start, limit) = (number(start)?, number(limit)?);
    if limit > 8192 || start > i32::MAX as usize - 8193 {
        return Err(err());
    }
    let signed = |v: &str| v.parse::<i64>().map_err(|_| err());
    let mut cur = State {
        i: start,
        ctx: CTX_VALX,
        wb: -1,
        wt: -1,
        nest: signed(nest)?,
        child: signed(child)?,
        prev: signed(prev)?,
        look: signed(look)?,
    };
    if cur.nest < 0
        || cur.nest >= start as i64
        || cur.child < -1
        || cur.child > start as i64
        || cur.prev < -1
        || cur.prev > start as i64
        || cur.look > start as i64 + 8193
        || cur.look < -1
        || !row.ends_with(" none none")
    {
        return Err(err());
    }
    let mut db = Store::default();
    db.rows[3].insert(cur.nest as usize, (*row).to_string());
    let mut text = Vec::new();
    io::stdin()
        .lock()
        .take(4 * 8193 + 1)
        .read_to_end(&mut text)?;
    let mut range = [-1, -1];
    let mut words = 0;
    while cur.i - start < limit {
        let p = cur.i - start;
        if text.get(p).is_some_and(|&c| spaces(c)) {
            let count = text[p..].iter().take_while(|&&c| spaces(c)).count();
            if p + count > limit {
                break;
            }
            record(&mut cur, &mut db);
            db.put(2, cur.i, CTX_VALX);
            cur.i += count;
        } else if let Some(entry) = element(&text, p, limit) {
            append(&mut cur, &mut db, start, entry).ok_or_else(err)?;
            changed_word(&mut range, cur.i);
            words += 1;
        } else {
            break;
        }
    }
    if words < 8 || cur.i - start < 128 {
        return Err(err());
    }
    let mut output = io::BufWriter::new(io::stdout().lock());
    write_frame(&mut output, &db, start, cur, row, false, range)
}
