//! Word and parameter expansion steps in the predictive shell parser.
//! An incomplete or context-sensitive match can return None: the caller
//! restores its checkpoint and the live Bash handler resumes at that token.
use super::ids::*;
use super::{Access, Hint, Model, State, Store};

// ANSI-C quotes are one parser step even when individual escape sequences
// receive different colors. First find the outer delimiter, then decode the
// escape lengths inside the confirmed body; an open quote falls back.
pub(super) fn ansi_quote(db: &mut Store, rest: &[char], cur: &mut State) -> Option<()> {
    let mut end = 2;
    while end < rest.len() && rest[end] != '\'' {
        end += if rest[end] == '\\' { 2 } else { 1 };
    }
    if end >= rest.len() || end >= 8192 {
        return None;
    }

    let i = cur.i;
    db.put(2, i, ATTR_QDEL);
    let mut pos = 2;
    while pos < end {
        let start = pos;
        if rest[pos] != '\\' {
            while pos < end && !matches!(rest[pos], '\\' | '\'') {
                pos += 1;
            }
            if pos == start {
                pos = end;
            }
            db.put(2, i + start, CTX_QUOT);
            continue;
        }
        if pos + 1 == end {
            db.put(2, i + pos, CTX_QUOT);
            break;
        }
        let escape = rest[pos + 1];
        pos += 2;
        let recognized = match escape {
            'a' | 'b' | 'e' | 'f' | 'n' | 'r' | 't' | 'v' | 'E' | '"' | '\'' | '\\' | '?' => true,
            '0'..='7' => {
                pos += rest[pos..end]
                    .iter()
                    .take(2)
                    .take_while(|c| matches!(c, '0'..='7'))
                    .count();
                true
            }
            'c' if pos < end => {
                pos += 1;
                true
            }
            'x' | 'u' | 'U' => {
                let digits = match escape {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let n = rest[pos..end]
                    .iter()
                    .take(digits)
                    .take_while(|c| c.is_ascii_hexdigit())
                    .count();
                pos += n;
                n > 0
            }
            _ => false,
        };
        db.put(2, i + start, if recognized { ATTR_QESC } else { CTX_QUOT });
    }
    db.put(2, i + end, ATTR_QDEL);
    cur.i += end + 1;
    Some(())
}

pub(super) fn brace_list(db: &mut Store, m: &Model, base: usize, cur: &mut State) -> Option<()> {
    let p = cur.i - base;
    let rest = &m.chars[p..m.end];
    let simple = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.');
    let first = 1 + rest[1..].iter().take_while(|c| simple(**c)).count();
    let end = 1 + rest[1..]
        .iter()
        .take_while(|c| simple(**c) || matches!(c, '_' | ','))
        .count();
    // A complete literal list has a fixed number of distinct parser steps.
    // Defer ranges, symbolic names, nested expansions and incomplete lists.
    if end >= 8192 || rest.get(end) != Some(&'}') || !rest[1..end].contains(&',') {
        return None;
    }

    if !m.brace_expansion || matches!(cur.ctx, CTX_CONDI | CTX_CONDQ | CTX_VRHS) {
        db.put(2, cur.i, cur.ctx);
        cur.i += first;
        return Some(());
    }
    // Beyond the initial brace prefix, Bash uses the ordinary word class.
    // In particular, extglob makes a bare '+' a separate parser step.
    if rest[first..end]
        .iter()
        .any(|c| *c != ',' && m.word_specials.contains(c))
    {
        return None;
    }
    cur.ctx = match cur.ctx {
        CTX_ARGQ => CTX_ARGI,
        CTX_ARGVR => CTX_ARGVI,
        CTX_ARGER => CTX_ARGEI,
        CTX_CONDQ => CTX_CONDI,
        CTX_VALQ => CTX_VALI,
        other => other,
    };
    let opening = cur.i;
    cur.push_nest(db, CTX_BRACE1, "none");
    db.put(2, cur.i, ATTR_BRACE);
    if first > 1 {
        db.put(2, cur.i + 1, CTX_BRACE1);
    }
    cur.i += first;
    while cur.i <= opening + end {
        cur.look = cur.look.max(cur.i as i64 + 1);
        db.put(0, cur.i, cur.stat());
        let k = cur.i - opening;
        match rest[k] {
            ',' => {
                db.put(2, cur.i, ATTR_BRACE);
                cur.i += 1;
                cur.ctx = CTX_BRACE2;
            }
            '}' => {
                db.put(2, cur.i, ATTR_BRACE);
                cur.i += 1;
                cur.pop_nest(db)?;
            }
            _ => {
                db.put(2, cur.i, cur.ctx);
                cur.i += rest[k..end].iter().take_while(|c| **c != ',').count();
            }
        }
    }
    Some(())
}

// Parse a single parameter reference. Dynamic color and the extra lookahead
// of an empty or unset parameter before ':' are resolved by the shell.
pub(super) fn dollar(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    nounset: bool,
) -> Option<()> {
    let p = cur.i - base;
    let rest = &m.chars[p..];
    if rest.starts_with(&['$', '(', '(']) && p + 3 <= m.end {
        db.put(2, cur.i, CTX_PARAM);
        cur.push_nest(db, CTX_EXPR, "$((");
        cur.i += 3;
        return Some(());
    }
    if rest.get(1) != Some(&'{') {
        let h = m.hints[p];
        if h.kind != b'v' {
            return None;
        }
        db.variable(&rest[1..h.len], cur.i + 1, Access::Read)?;

        db.put(2, cur.i, CTX_PARAM);
        cur.i += h.len;
        return Some(());
    }
    let length = rest.get(2) == Some(&'#');
    let indirect = rest.get(2) == Some(&'!');
    let at = 2 + usize::from(length || indirect);
    let ch = *rest.get(at)?;
    let end = if ch.is_ascii_alphabetic() || ch == '_' {
        at + rest[at..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .count()
    } else if "0123456789-*@?$".contains(ch)
        && !matches!(rest.get(at + 1), Some(c) if ch.is_ascii_digit() && c.is_ascii_digit())
    {
        at + 1
    } else {
        return None;
    };
    let next = rest.get(end);
    if (length && !matches!(next, Some('}' | '['))) || (indirect && matches!(next, Some('@' | '*')))
    {
        return None;
    }
    // Numeric and special parameters do not include an optional subscript in
    // the canonical regex. Leave erroneous forms to Bash.
    let indexed = next == Some(&'[');
    if indexed && !(ch.is_ascii_alphabetic() || ch == '_') {
        return None;
    }
    if p + end + usize::from(indexed) > m.end {
        return None;
    }
    let access = if nounset || matches!(next, Some(':' | '?')) {
        Access::Braced
    } else {
        Access::Read
    };
    db.variable(&rest[at..end], cur.i + at, access)?;

    let quoted = cur.ctx == CTX_QUOT
        || matches!(cur.ctx, CTX_PWORD | CTX_PWORDR | CTX_EXPR)
            && cur.nest >= 0
            && db.rows[3]
                .get(&(cur.nest as usize))
                .is_some_and(|row| row.ends_with(" \"${"));
    db.put(2, cur.i, CTX_PARAM);
    cur.push_nest(db, CTX_PARAM, if quoted { "\"${" } else { "${" });
    cur.i += end;
    if indexed {
        cur.push_nest(db, CTX_EXPR, "v[");
        db.put(2, cur.i, CTX_EXPR);
        cur.i += 1;
    }
    Some(())
}

pub(super) fn parameter_operator(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
) -> Option<()> {
    let p = cur.i - base;
    let rest = &m.chars[p..];
    let first = rest[0];
    let second = rest.get(1);
    let (len, ctx) = match first {
        ':' if matches!(second, Some('-' | '?' | '=' | '+')) => (2, CTX_PWORD),
        '-' | '?' | '=' | '+' => (1, CTX_PWORD),
        '#' | '%' => (1 + usize::from(second == Some(&first)), CTX_PWORD),
        ':' => (1, CTX_EXPR),
        '/' => (
            1 + usize::from(matches!(second, Some('/' | '#' | '%'))),
            CTX_PWORDR,
        ),
        _ => return None,
    };
    // The tilde check consumes a leading colon in the same parser step
    // as the parameter operator. A following tilde still needs Bash.
    let colon = ctx == CTX_PWORD && rest.get(len) == Some(&':');
    let width = len + usize::from(colon);
    if p + width > m.end
        || (ctx == CTX_PWORD && (rest.get(width) == Some(&'~') || colon && !m.mixed))
    {
        return None;
    }
    db.put(2, cur.i, if ctx == CTX_EXPR { CTX_EXPR } else { CTX_PARAM });
    if colon {
        db.put(2, cur.i + len, CTX_PWORD);
    }
    cur.i += width;
    cur.ctx = ctx;
    Some(())
}

// A closed bracket expression in a parameter expansion inherits its parent's
// word separators. Keep the whole expression speculative, so an incomplete
// class or a delimiter can resume at the opening bracket in the Bash parser.
pub(super) fn bracket_expression(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
) -> Option<()> {
    let start = cur.i;
    let enclosing = cur.ctx;
    let special = match enclosing {
        CTX_CONDI => &m.word_specials,
        CTX_PWORDR => &m.replacement_specials,
        _ => &m.parameter_specials,
    };
    if enclosing == CTX_CONDI {
        cur.push_nest(db, CTX_BRAX, "none");
    } else {
        cur.push_nest(db, CTX_BRAX, &format!("glob_ctx={enclosing}"));
    }
    db.put(2, start, ATTR_GLOB);
    cur.i += 1;
    if m.chars.get(cur.i - base) == Some(&'!') {
        cur.i += 1;
    }
    // Immediately after the opening bracket ']' is a literal. Nested POSIX
    // classes and unfinished input remain with Bash.
    if matches!(m.chars.get(cur.i - base), None | Some(']' | '[')) {
        return None;
    }
    while cur.i - base < m.end && cur.i - start < 8192 {
        let p = cur.i - base;
        let c = m.chars[p];
        cur.look = cur.look.max(cur.i as i64 + 1);
        db.put(0, cur.i, cur.stat());
        if c == '$' && m.hints[p].kind == b'v' {
            dollar(db, m, base, cur, false)?;
        } else if cur.ctx == CTX_QUOT {
            if c == '$' {
                return None;
            }
            super::quote_literal(db, m, base, cur)?;
        } else if c == '$' && m.chars.get(p + 1) == Some(&'\'') {
            ansi_quote(db, &m.chars[p..m.end], cur)?;
        } else if c == ']' {
            db.put(2, cur.i, ATTR_GLOB);
            cur.i += 1;
            return cur.pop_nest(db);
        } else if matches!(c, '\'' | '"') && matches!(m.hints[p].kind, b'j' | b'q' | b'o') {
            quoted_word(db, cur, m.hints[p]);
        } else {
            let plain = |c: &char| {
                (c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) && !special.contains(c)
            };
            let len = m.chars[p..m.end].iter().take_while(|c| plain(c)).count();
            // Bash consumes a complete plain run at once, including other
            // ordinary letters not covered by our conservative alphabet.
            if len == 0 || !matches!(m.chars.get(p + len), Some(']' | '\'' | '"' | '$')) {
                return None;
            }
            db.put(2, cur.i, CTX_BRAX);
            cur.i += len;
        }
    }
    None
}

pub(super) fn parameter_word(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    nounset: bool,
) -> Option<()> {
    let p = cur.i - base;
    let rest = &m.chars[p..];
    let specials = if cur.ctx == CTX_PWORDR {
        &m.replacement_specials
    } else {
        &m.parameter_specials
    };
    let len = rest.iter().take_while(|c| !specials.contains(c)).count();
    if len != 0 && p + len <= m.end {
        db.put(2, cur.i, cur.ctx);
        cur.i += len;
        return Some(());
    }
    match rest[0] {
        '[' if m.mixed => bracket_expression(db, m, base, cur),
        '$' if m.mixed && rest.get(1) == Some(&'\'') => {
            ansi_quote(db, &m.chars[p..m.end], cur)
        }
        '$' => dollar(db, m, base, cur, nounset),
        '/' if cur.ctx == CTX_PWORDR => {
            db.put(2, cur.i, CTX_PARAM);
            cur.ctx = CTX_PWORD;
            cur.i += 1;
            Some(())
        }
        '*' | '?' if rest.get(1) != Some(&'(') => {
            db.put(2, cur.i, ATTR_GLOB);
            cur.i += 1;
            Some(())
        }
        '\\' if p + 2 <= m.end => {
            db.put(2, cur.i, ATTR_QESC);
            cur.i += 2;
            Some(())
        }
        '\'' | '"' if matches!(m.hints[p].kind, b'j' | b'q' | b'o') => {
            quoted_word(db, cur, m.hints[p]);
            Some(())
        }
        _ => None,
    }
}

pub(super) fn quoted_word(db: &mut Store, cur: &mut State, h: Hint) {
    db.put(2, cur.i, ATTR_QDEL);
    db.put(2, cur.i + 1, CTX_QUOT);
    if h.kind == b'o' {
        cur.push_nest(db, CTX_QUOT, "none");
    } else {
        db.put(2, cur.i + h.len - 1, ATTR_QDEL);
    }
    cur.i += h.len;
}
