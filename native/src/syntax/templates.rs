//! Precompute disjoint spans of Bash grammar at independently identifiable
//! word or function-body boundaries. Each span carries its entry state, the
//! outer brace record, aliases to check and live variable lookups. Only the
//! shell can establish that a particular prediction matches the actual parse.
//! All offsets, links and budgets below count Bash characters, not bytes.
use super::{scan, write_hints, Table};
#[path = "expansions.rs"]
mod expansions;
#[path = "quoted_frame.rs"]
mod quoted_frame;
pub(super) use quoted_frame::argument_frame;
#[path = "indexed.rs"]
mod indexed;
use expansions::{ansi_quote, brace_list, dollar, parameter_operator, parameter_word, quoted_word};
pub(super) use indexed::index_frame;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Write};
#[allow(dead_code, non_upper_case_globals)]
mod ids {
    include!(concat!(env!("OUT_DIR"), "/syntax_ids.rs"));
}
use ids::*;
const MAX_CHARS: usize = 256 * 1024;

fn err() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid syntax template request",
    )
}
const MODES: &[i64] = &[
    CTX_CMDX, CTX_CMDX1, CTX_ARGX, CTX_CONDX, CTX_ARGVX, CTX_CMDXE, CTX_VALX, CTX_FNAMEX,
    CTX_CMDXT, CTX_ARGEX, CTX_CMDXV, CTX_FARGX1, CTX_CMDXD0, CTX_CMDXD,
];
#[derive(Clone, Copy, Default)]
struct Hint {
    kind: u8,
    len: usize,
    look: usize,
}
struct Model {
    mixed: bool,
    chars: Vec<char>,
    hints: Vec<Hint>,
    word_specials: HashSet<char>,
    expr_specials: HashSet<char>,
    brace_expansion: bool,
    parameter_specials: HashSet<char>,
    replacement_specials: HashSet<char>,
    end: usize,
}
#[derive(Clone, Copy, Default)]
struct Edge {
    next: usize,
    ctx: i64,
    color: i64,
    word: i64,
    look: usize,
    quoted: bool,
}
impl Model {
    fn edge(&self, i: usize, ctx: i64) -> Option<Edge> {
        let mut h = *self.hints.get(i)?;
        if h.len == 0 {
            // A line continuation can end inside a lexical whitespace run.
            // Recompute its suffix from the actual grammar boundary.
            let len = self.chars[i..]
                .iter()
                .take_while(|c| matches!(c, ' ' | '\t' | '\n'))
                .count();
            if len == 0 || i + len > self.end {
                return None;
            }
            h.len = len;
            h.kind = if self.chars[i..i + len].contains(&'\n') {
                b'n'
            } else {
                b's'
            };
        }
        let mut e = Edge {
            next: i + h.len,
            ctx,
            color: ctx,
            word: 0,
            look: i + 1,
            quoted: false,
        };
        match h.kind {
            b's' | b'n' => {
                if matches!(ctx, CTX_FNAMEX | CTX_FARGX1) && h.kind == b'n' {
                    return None;
                }
                if h.kind == b'n'
                    && matches!(
                        ctx,
                        CTX_ARGX | CTX_ARGVX | CTX_ARGEX | CTX_CMDXE | CTX_CMDXT | CTX_CMDXV
                    )
                {
                    e.ctx = CTX_CMDX
                }
                if ctx == CTX_CMDXD0 && h.kind == b'n' {
                    e.ctx = CTX_CMDXD;
                }
                e.color = e.ctx;
            }
            b'c' => {
                if matches!(ctx, CTX_FNAMEX | CTX_FARGX1 | CTX_CMDXD | CTX_CMDXD0) {
                    return None;
                }
                e.color = ATTR_COMMENT;
            }
            b'e' if ctx == CTX_CMDXD0 && self.chars[i] == ';' && h.len == 1 => {
                e.color = ATTR_DEL;
                e.ctx = CTX_CMDXD;
            }
            b'e' | b'p' => {
                if !matches!(
                    ctx,
                    CTX_ARGX | CTX_ARGVX | CTX_ARGEX | CTX_CMDXE | CTX_CMDXV
                ) {
                    return None;
                }
                e.color = ATTR_DEL;
                e.ctx = if h.kind == b'p' { CTX_CMDX1 } else { CTX_CMDX };
            }
            b'w' | b'q' | b'j' => {
                if h.kind != b'w' {
                    if !matches!(
                        self.chars.get(e.next),
                        None | Some(' ' | '\t' | '\n' | '|' | '&' | ';')
                    ) {
                        return None;
                    }
                    e.quoted = true;
                }
                match ctx {
                    CTX_CMDXD | CTX_CMDXD0
                        if self.chars[i..e.next] == ['d', 'o'] && h.kind == b'w' =>
                    {
                        e.ctx = CTX_CMDX1;
                        e.word = CTX_CMDI;
                        e.color = ATTR_KEYWORD_MID;
                        return Some(e);
                    }
                    CTX_ARGX => e.word = CTX_ARGI,
                    CTX_ARGVX => e.word = CTX_ARGVI,
                    CTX_ARGEX => e.word = CTX_ARGEI,
                    CTX_CONDX => e.word = CTX_CONDI,
                    CTX_VALX => e.word = CTX_VALI,
                    CTX_CMDX | CTX_CMDX1 | CTX_CMDXT | CTX_CMDXV | CTX_CMDXE => {
                        if e.quoted {
                            return None;
                        }
                        let name: String = self.chars[i..e.next].iter().collect();
                        e.word = CTX_CMDI;
                        match name.as_str() {
                            "for"
                                if self.mixed
                                    && matches!(ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXT) =>
                            {
                                let begin = skip_horizontal(&self.chars, e.next, self.end);
                                if self.chars.get(begin..begin + 2) != Some(&['(', '('])
                                    && !matches!(self.chars.get(begin), Some(c) if c.is_ascii_alphabetic() || *c == '_')
                                {
                                    return None;
                                }
                                e.ctx = CTX_FARGX1;
                                e.color = ATTR_KEYWORD_BEGIN;
                                return Some(e);
                            }
                            "case"
                                if self.mixed
                                    && matches!(ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXT)
                                    && matches!(self.chars.get(e.next), Some(' ' | '\t')) =>
                            {
                                e.ctx = CTX_CARGX1;
                                e.color = ATTR_KEYWORD_BEGIN;
                                return Some(e);
                            }
                            "time" | "for" | "select" | "case" | "coproc" => return None,
                            "if" | "while" | "until" | "function"
                                if ctx != CTX_CMDXE && ctx != CTX_CMDXV =>
                            {
                                if name == "function" {
                                    e.ctx = CTX_FNAMEX;
                                    e.color = ATTR_KEYWORD;
                                } else {
                                    e.ctx = CTX_CMDX1;
                                    e.color = ATTR_KEYWORD_BEGIN;
                                }
                                return Some(e);
                            }
                            "done" | "fi" | "esac" | "then" | "elif" | "else" | "do"
                                if ctx != CTX_CMDX1 && ctx != CTX_CMDXV =>
                            {
                                if matches!(name.as_str(), "done" | "fi" | "esac") {
                                    e.ctx = CTX_CMDXE;
                                    e.color = ATTR_KEYWORD_END;
                                } else {
                                    e.ctx = CTX_CMDX1;
                                    e.color = ATTR_KEYWORD_MID;
                                }
                                return Some(e);
                            }
                            "if" | "while" | "until" | "function" | "done" | "fi" | "esac"
                            | "then" | "elif" | "else" | "do" => return None,
                            _ if ctx != CTX_CMDXE && h.look > 0 => {
                                e.ctx = match name.as_str() {
                                    "declare" | "readonly" | "typeset" | "local" | "export"
                                    | "alias" => CTX_ARGVX,
                                    "eval" => CTX_ARGEX,
                                    _ => CTX_ARGX,
                                };
                                e.look = e.next + h.look;
                            }
                            _ => return None,
                        }
                    }
                    _ => return None,
                }
                e.color = if e.quoted { ATTR_QDEL } else { e.word };
            }
            _ => return None,
        }
        Some(e)
    }
}
#[derive(Clone, Copy)]
#[repr(u8)]
enum Access {
    Read,
    Write,
    Arithmetic,
    Braced,
}

#[derive(Default)]
struct Store<'a> {
    saved_readers: bool,
    external_variables: &'a [&'a str],
    rows: [BTreeMap<usize, String>; 4],
    resolved: Vec<(usize, String, Access)>,
    version: i64,
    observed_words: HashSet<String>,
    used_comment: bool,
    undo: Vec<(usize, usize, Option<String>)>,
}
impl Store<'_> {
    fn put(&mut self, tab: usize, pos: usize, v: impl ToString) {
        let previous = self.rows[tab].insert(pos, v.to_string());
        self.undo.push((tab, pos, previous));
    }
    fn checkpoint(&mut self) -> usize {
        self.undo.clear();
        self.resolved.len()
    }
    fn rollback(&mut self, queries: usize) {
        for (table, index, old) in self.undo.drain(..).rev() {
            if let Some(value) = old {
                self.rows[table].insert(index, value);
            } else {
                self.rows[table].remove(&index);
            }
        }
        self.resolved.truncate(queries);
    }
    fn cell(&self, tab: usize, pos: usize) -> String {
        self.rows[tab].get(&pos).cloned().unwrap_or_default()
    }
    fn variable(&mut self, chars: &[char], pos: usize, access: Access) -> Option<()> {
        let name: String = chars.iter().collect();
        let saved = self.saved_readers && matches!(name.as_str(), "IFS" | "BASH_REMATCH");
        if (!saved && (self.external_variables.contains(&name.as_str()) || name.starts_with("BASH")))
            || name.starts_with("_ble_syntax_")
            || name.starts_with("_ble_local_")
            || name.starts_with("__ble_")
            || name.starts_with("COMP_")
            || name.starts_with("EPOCH")
            || matches!(
                name.as_str(),
                "_" | "COMPREPLY"
                    | "DIRSTACK"
                    | "FUNCNAME"
                    | "GROUPS"
                    | "LINENO"
                    | "PIPESTATUS"
                    | "RANDOM"
                    | "SECONDS"
                    | "SRANDOM"
            )
        {
            return None;
        }
        self.resolved.push((pos, name, access));
        self.put(2, pos, ATTR_VAR);
        Some(())
    }
}
fn distance(i: usize, p: i64) -> i64 {
    if p < 0 {
        p
    } else {
        i as i64 - p
    }
}
#[derive(Clone, Copy)]
struct State {
    i: usize,
    ctx: i64,
    wb: i64,
    wt: i64,
    nest: i64,
    child: i64,
    prev: i64,
    look: i64,
}
impl State {
    fn record(&mut self, db: &mut Store) {
        self.look = self.look.max(self.i as i64 + 1);
        db.put(0, self.i, self.stat());
    }

    fn stat(self) -> String {
        let Self {
            i,
            ctx,
            wb,
            wt,
            nest,
            child,
            prev,
            look,
        } = self;
        format!(
            "{ctx} {} {wt} {} {} {} none {}",
            distance(i, wb),
            distance(i, nest),
            distance(i, child),
            distance(i, prev),
            look - i as i64
        )
    }
    fn reset(&mut self, db: &Store) -> Option<()> {
        self.prev = if self.nest < 0 {
            -1
        } else {
            let r = db.cell(3, self.nest as usize);
            let c: i64 = r.split_ascii_whitespace().nth(4)?.parse().ok()?;
            if c < 0 {
                c
            } else {
                self.nest - c
            }
        };
        Some(())
    }
    fn push_word(&mut self) -> bool {
        if self.wb >= 0 {
            return true;
        }
        let outer = self.ctx;
        let inner = match outer {
            CTX_ARGX => CTX_ARGI,
            CTX_ARGVX => CTX_ARGVI,
            CTX_ARGEX => CTX_ARGEI,
            CTX_CONDX => CTX_CONDI,
            CTX_FARGX1 => CTX_FARGI1,
            CTX_FARGX2 => CTX_FARGI2,
            CTX_FARGX3 => CTX_FARGI3,
            CTX_CARGX1 => CTX_CARGI1,
            CTX_CARGX2 => CTX_CARGI2,
            CTX_CPATX => CTX_CPATI,
            CTX_VALX => CTX_VALI,
            CTX_CMDX | CTX_CMDX1 | CTX_CMDXV | CTX_CMDXT => CTX_CMDI,
            _ => return false,
        };
        self.ctx = inner;
        self.wt = if matches!(outer, CTX_CONDX | CTX_VALX) {
            inner
        } else {
            outer
        };
        self.wb = self.i as i64;
        self.prev = self.child;
        self.child = -1;
        true
    }
    fn push_nest(&mut self, db: &mut Store, ctx: i64, ntype: &str) {
        let i = self.i;
        db.put(
            3,
            i,
            format!(
                "{} {} {} {} {} {} none {ntype}",
                self.ctx,
                distance(i, self.wb),
                self.wt,
                distance(i, self.nest),
                distance(i, self.child),
                distance(i, self.prev)
            ),
        );
        self.ctx = ctx;
        self.nest = i as i64;
        self.wb = -1;
        self.wt = -1;
        self.prev = self.child;
        self.child = -1;
    }
    fn can_pop(&self, db: &Store) -> bool {
        if self.nest < 0 {
            return false;
        }
        let row = db.cell(3, self.nest as usize);
        let p: Vec<_> = row.split_ascii_whitespace().collect();
        p.len() == 8 && p[6] == "none" && p[..6].iter().all(|v| v.parse::<i64>().is_ok())
    }
    fn pop_nest(&mut self, db: &mut Store) -> Option<()> {
        let at = self.nest;
        if at < 0 {
            return None;
        }
        let r = db.cell(3, at as usize);
        let p: Vec<_> = r.split_ascii_whitespace().collect();
        if p.len() != 8 || p[6] != "none" {
            return None;
        }
        let nn: Vec<i64> = p[..6]
            .iter()
            .map(|x| x.parse())
            .collect::<Result<_, _>>()
            .ok()?;
        self.tree(db, format!("n{}", p[7]), at);
        let rel = |k: i64| if k < 0 { k } else { at - k };
        self.ctx = nn[0];
        self.wb = rel(nn[1]);
        self.wt = nn[2];
        self.nest = rel(nn[3]);
        self.child = self.i as i64;
        self.prev = rel(nn[5]);
        Some(())
    }
    fn tree(&self, db: &mut Store, ty: impl std::fmt::Display, start: i64) {
        let end = self.i;
        db.put(
            1,
            end - 1,
            format!(
                "{ty} {} {} {} - {}",
                end as i64 - start,
                distance(end, self.child),
                distance(end, self.prev),
                db.cell(1, end - 1)
            ),
        );
    }
    fn endword(&mut self, db: &mut Store, rest: &[char], count: &mut [i64; 2]) -> bool {
        if self.wb < 0 {
            return true;
        }
        let delim = match rest.first() {
            None | Some(' ' | '\t' | '\n' | '|' | '&' | ';' | '(' | ')') => true,
            Some('<' | '>') if matches!(self.ctx, CTX_VALI | CTX_VALQ | CTX_CONDI | CTX_CONDQ) => {
                true
            }
            Some('<' | '>') => {
                self.look = self.look.max(self.i as i64 + 2);
                rest.get(1) != Some(&'(')
            }
            _ => false,
        };
        if !delim {
            return true;
        }
        self.ctx = match self.ctx {
            CTX_ARGI | CTX_ARGQ => CTX_ARGX,
            CTX_ARGVI | CTX_ARGVR => CTX_ARGVX,
            CTX_ARGEI | CTX_ARGER => CTX_ARGEX,
            CTX_VRHS => CTX_CMDXV,
            CTX_VALI | CTX_VALQ => CTX_VALX,
            CTX_CONDI | CTX_CONDQ => CTX_CONDX,
            CTX_FARGI1 => CTX_FARGX2,
            CTX_FARGI2 | CTX_FARGI3 => CTX_FARGX3,
            CTX_CARGI1 => CTX_CARGX2,
            CTX_CARGI2 => CTX_CASE,
            CTX_CPATI => CTX_CPATX0,
            _ => return false,
        };
        let ty = match self.wt {
            CTX_ARGX => CTX_ARGI,
            CTX_ARGVX => CTX_ARGVI,
            CTX_ARGEX => CTX_ARGEI,
            CTX_ARGX0 => ATTR_ERR,
            CTX_FARGX1 => CTX_FARGI1,
            CTX_FARGX2 => CTX_FARGI2,
            CTX_CARGX1 | CTX_FARGX3 => CTX_ARGI,
            CTX_CARGX2 => CTX_CARGI2,
            CTX_CPATX => CTX_CPATI,
            _ => self.wt,
        };
        self.tree(db, ty, self.wb);
        self.wb = -1;
        self.wt = -1;
        self.child = self.i as i64;
        if self.reset(db).is_none() {
            return false;
        }
        changed_word(count, self.i);
        true
    }
}
fn changed_word(range: &mut [i64; 2], end: usize) {
    if range[0] < 0 {
        range[0] = end as i64;
    }
    range[1] = end as i64;
}

fn delimiter(c: Option<&char>) -> bool {
    matches!(c, None | Some(' ' | '\t' | '\n' | ';' | '&' | '|'))
}

fn skip_horizontal(chars: &[char], mut at: usize, limit: usize) -> usize {
    while at < limit && matches!(chars[at], ' ' | '\t') {
        at += 1;
    }
    at
}
// Accept the identifier and optional empty argument list only when the body
// starts with a delimited brace. The live parser checks the resulting parent.
fn function_brace(chars: &[char], end: usize, limit: usize) -> Option<(usize, usize, usize)> {
    let left = skip_horizontal(chars, end, limit);
    let after = if chars.get(left..left + 2) == Some(&['(', ')']) {
        left + 2
    } else {
        left
    };
    let brace = skip_horizontal(chars, after, limit);
    if brace < limit
        && chars[brace] == '{'
        && matches!(chars.get(brace + 1), Some(' ' | '\t' | '\n'))
    {
        Some((left, after, brace))
    } else {
        None
    }
}

fn function_name(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    count: &mut [i64; 2],
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;

    let mut end = p;
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./-#".contains(c);
    while end < m.end && (plain(chars[end]) || chars[end] == ':') {
        end += 1;
    }
    let (left, after, brace) = function_brace(chars, end, m.end)?;
    let child = cur.child;
    let start = cur.i;
    cur.wb = start as i64;
    cur.wt = CTX_FNAMEX;
    cur.prev = child;
    cur.child = -1;
    cur.ctx = CTX_FNAMEI;
    let mut k = p;
    while k < end {
        if k != p {
            cur.look = cur.look.max(cur.i as i64 + 1);
            db.put(0, cur.i, cur.stat());
        }
        db.put(2, cur.i, CTX_FNAMEI);
        if chars[k] == ':' {
            k += 1;
        } else {
            while k < end && plain(chars[k]) {
                k += 1;
            }
        }
        cur.i = base + k;
    }
    cur.tree(db, CTX_FNAMEI, start as i64);
    cur.wb = -1;
    cur.wt = -1;
    cur.child = cur.i as i64;
    cur.reset(db)?;
    changed_word(count, cur.i);
    if end < left {
        db.put(2, base + end, CTX_FNAMEX);
    }
    if after > left {
        db.put(2, base + left, ATTR_DEL);
        cur.i = base + after;
    } else {
        cur.i = base + brace;
    }
    cur.ctx = CTX_CMDXC;
    cur.look = cur.look.max(cur.i as i64 + 1);
    return Some(());
}
fn condition_operator(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    count: &mut [i64; 2],
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;
    if cur.ctx == CTX_CONDX && matches!(chars[p], '|' | '&' | '(' | ')') {
        db.put(2, i, CTX_CONDI);
        cur.i += 1;
        return Some(());
    }
    if m.mixed
        && chars[p] == '='
        && chars.get(p + 1) == Some(&'~')
        && p + 2 <= m.end
        && delimiter(chars.get(p + 2))
    {
        // Bash records the tilde separately inside the same condition word.
        cur.push_word();
        db.put(2, i, CTX_CONDI);
        cur.i += 1;
        cur.record(db);
        db.put(2, cur.i, CTX_CONDI);
        cur.i += 1;
        return Some(());
    }
    if cur.ctx == CTX_CONDX && chars[p] == '=' {
        let mut k = p + 1;
        if chars.get(k) == Some(&'=') {
            k += 1;
        }
        if k <= m.end && delimiter(chars.get(k)) {
            db.put(2, i, CTX_CONDI);
            cur.i = base + k;
            db.put(
                1,
                cur.i - 1,
                format!(
                    "{CTX_CONDI} {} -1 {} - {}",
                    k - p,
                    distance(cur.i, cur.child),
                    db.cell(1, cur.i - 1)
                ),
            );
            cur.child = cur.i as i64;
            cur.reset(db)?;
            changed_word(count, cur.i);
            return Some(());
        }
    }
    None
}

fn finish_command(
    db: &mut Store,
    cur: &mut State,
    count: &mut [i64; 2],
    i: usize,
    next: usize,
) -> Option<()> {
    cur.tree(db, CTX_CMDI, i as i64);
    cur.wb = -1;
    cur.wt = -1;
    cur.child = cur.i as i64;
    cur.reset(db)?;
    cur.ctx = CTX_ARGX;
    cur.look = cur.look.max((next + 1) as i64);
    changed_word(count, cur.i);
    Some(())
}

fn extended_command(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    count: &mut [i64; 2],
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;
    if cur.wb < 0 && matches!(cur.ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXT | CTX_CMDXV) {
        if chars[p] == '!' && delimiter(chars.get(p + 1)) {
            db.observed_words.insert("!".into());
            db.put(2, i, ATTR_KEYWORD);
            cur.i += 1;
            db.put(
                1,
                cur.i - 1,
                format!(
                    "{CTX_CMDI} 1 -1 {} - {}",
                    distance(cur.i, cur.child),
                    db.cell(1, cur.i - 1)
                ),
            );
            cur.child = cur.i as i64;
            cur.reset(db)?;
            cur.ctx = CTX_CMDXT;
            changed_word(count, cur.i);
            return Some(());
        }
        // A whole quoted parameter cannot be an alias or a keyword. Keep
        // the quote child and resolve the variable through the usual query.
        if m.mixed && chars[p..].starts_with(&['"', '$']) && m.hints[p].kind == b'o' {
            let len = identifier_length(&chars[p + 2..]);
            let end = p + len + 3;
            if len == 0 || end > m.end || chars[end - 1] != '"' || !delimiter(chars.get(end)) {
                return None;
            }
            let next = skip_horizontal(chars, end, chars.len());
            if chars.get(next) == Some(&'(') {
                return None;
            }
            cur.push_word();
            quoted_word(db, cur, m.hints[p]);
            cur.record(db);
            dollar(db, m, base, cur, false)?;
            cur.record(db);
            quote_literal(db, m, base, cur)?;
            if cur.i != base + end || cur.ctx != CTX_CMDI {
                return None;
            }
            return finish_command(db, cur, count, i, base + next);
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "_./-#".contains(c);
        if chars[p].is_ascii_alphanumeric() || chars[p] == '_' {
            let mut end = p;
            while end < m.end && (plain(chars[end]) || chars[end] == ':') {
                end += 1;
            }
            // In a command such as tool-{arch}/run a plain identifier in
            // braces opens Bash's tentative brace context. A list or range
            // has different token boundaries and is left to the live parser.
            let mut group = None;
            if m.mixed && end > p && chars.get(end) == Some(&'{') {
                let opening = end;
                end += 1;
                while end < m.end && chars[end].is_ascii_alphanumeric() {
                    end += 1;
                }
                if end == opening + 1 || chars.get(end) != Some(&'}') || end >= m.end {
                    return None;
                }
                end += 1;
                group = Some((opening, end));
                while end < m.end && plain(chars[end]) {
                    end += 1;
                }
            }
            if end > p
                && (group.is_some() || chars[p..end].iter().any(|c| matches!(c, ':' | '#')))
                && delimiter(chars.get(end))
            {
                let mut k = end;
                while matches!(chars.get(k), Some(' ' | '\t')) {
                    k += 1;
                }
                if chars.get(k) == Some(&'(') {
                    return None;
                }
                let name: String = chars[p..end].iter().collect();
                db.observed_words.insert(name);
                cur.push_word();
                let mut pos = p;
                while pos < end {
                    if pos != p {
                        cur.look = cur.look.max(cur.i as i64 + 1);
                        db.put(0, cur.i, cur.stat());
                    }
                    if let Some((_, after)) = group.filter(|(opening, _)| *opening == pos) {
                        if m.brace_expansion {
                            cur.push_nest(db, CTX_BRACE1, "none");
                            db.put(2, cur.i, ATTR_BRACE);
                            db.put(2, cur.i + 1, CTX_BRACE1);
                        } else {
                            db.put(2, cur.i, cur.ctx);
                        }
                        pos = after;
                    } else {
                        db.put(2, cur.i, cur.ctx);
                        if chars[pos] == ':' {
                            pos += 1;
                        } else {
                            while pos < end && plain(chars[pos]) {
                                pos += 1;
                            }
                        }
                    }
                    cur.i = base + pos;
                }
                if cur.ctx == CTX_BRACE1 {
                    cur.pop_nest(db)?;
                }
                return finish_command(db, cur, count, i, base + k);
            }
        }
    }
    None
}
fn quote_literal(db: &mut Store, m: &Model, base: usize, cur: &mut State) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;
    if cur.ctx == CTX_QUOT {
        match chars[p] {
            '"' if cur.can_pop(db) => {
                db.put(2, i, ATTR_QDEL);
                cur.i += 1;
                cur.pop_nest(db)?;
                return Some(());
            }
            c if !matches!(c, '\\' | '`' | '!') => {
                let len = chars[p..]
                    .iter()
                    .take_while(|c| !matches!(c, '\\' | '`' | '!' | '$' | '"'))
                    .count();
                if p + len > m.end {
                    return None;
                }
                db.put(2, i, CTX_QUOT);
                cur.i += len;
                return Some(());
            }
            _ => return None,
        }
    }
    None
}
fn compound(
    db: &mut Store,
    base: usize,
    cur: &mut State,
    count: &mut [i64; 2],
    h: Hint,
) -> Option<()> {
    let i = cur.i;
    let end = i - base + h.len;
    match h.kind {
        b'b' if cur.wb < 0 && matches!(cur.ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXT | CTX_CMDXC) => {
            cur.reset(db)?;
            cur.ctx = if h.len == 2 && db.version < 50200 {
                CTX_ARGX0
            } else {
                CTX_CMDXE
            };
            if h.len == 2 {
                db.put(2, i, ATTR_DEL);
                db.put(2, i + 1, "");
                cur.push_nest(db, CTX_CONDX, "none");
            } else {
                db.put(2, i, ATTR_KEYWORD_BEGIN);
                cur.push_nest(db, CTX_CMDX1, "cmd_brace");
            }
            cur.i = base + end;
            cur.child = cur.i as i64;
            db.put(1, cur.i - 1, format!("{CTX_CMDI} {} -1 -1 - ", h.len));
            changed_word(count, cur.i);
        }
        b'd' if cur.wb < 0 && cur.can_pop(db) => {
            let (ty, attr) = if h.len == 2 && cur.ctx == CTX_CONDX {
                (CTX_CONDI, ATTR_DEL)
            } else if h.len == 1
                && matches!(cur.ctx, CTX_CMDX | CTX_CMDXT | CTX_CMDXE)
                && db.cell(3, cur.nest as usize).ends_with(" cmd_brace")
            {
                (CTX_CMDI, ATTR_KEYWORD_END)
            } else {
                return None;
            };
            db.put(2, i, attr);
            cur.i = base + end;
            db.put(
                1,
                cur.i - 1,
                format!(
                    "{ty} {} -1 {} - {}",
                    h.len,
                    distance(cur.i, cur.child),
                    db.cell(1, cur.i - 1)
                ),
            );
            cur.child = cur.i as i64;
            cur.reset(db)?;
            cur.pop_nest(db)?;
            changed_word(count, cur.i);
        }
        _ => return None,
    }
    Some(())
}
// At the beginning of a word Bash checks for assignments and array subscripts
// before consuming plain text. A bare '+' after an identifier adds lookahead
// even when no assignment follows, so leave that prefix to the live parser.
fn identifier_length(chars: &[char]) -> usize {
    if !matches!(chars.first(), Some(c) if c.is_ascii_alphabetic() || *c == '_') {
        return 0;
    }
    chars
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
        .count()
}

fn ambiguous_prefix(chars: &[char]) -> bool {
    let n = identifier_length(chars);
    n != 0 && matches!(chars.get(n), Some('=' | '+' | '['))
}

// Commit the bracket and assignment together. A standalone bracket may
// still turn into a glob, so it must not leave an assignment checkpoint.
fn array_assignment(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    name: usize,
) -> Option<()> {
    let p = cur.i - base;
    let rest = &m.chars[p..m.end];
    let subscript = rest.get(name + 1..)?;
    let n = subscript
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
        .count();
    if n == 0
        || name + n + 3 > 8192
        || subscript.get(n..n + 2) != Some(&[']', '='])
        || matches!(m.chars.get(p + name + n + 3), Some('~' | '('))
    {
        return None;
    }
    db.variable(&rest[..name], cur.i, Access::Write)?;
    cur.push_word();
    cur.ctx = match cur.ctx {
        CTX_CMDI => CTX_VRHS,
        CTX_ARGVI => CTX_ARGVR,
        CTX_ARGEI => CTX_ARGER,
        _ => return None,
    };
    cur.wt = ATTR_VAR;
    cur.i += name;
    db.put(2, cur.i, CTX_EXPR);
    cur.push_nest(db, CTX_EXPR, "a[");
    cur.i += 1;
    let close = cur.i + n;
    while cur.i < close {
        cur.record(db);
        arithmetic(db, m, base, cur)?;
    }
    if cur.i != close {
        return None;
    }
    cur.record(db);
    db.put(2, cur.i, CTX_EXPR);
    cur.i += 1;
    cur.pop_nest(db)?;
    cur.i += 1;
    Some(())
}

// A leading identifier followed by a bracket is tentatively an array
// subscript. Bash opens the bracket in the same step as the identifier.
// Leave assignment suffixes and nonliteral classes to the live parser.
fn pattern_class(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    name: usize,
) -> Option<()> {
    let rest = &m.chars[cur.i - base..];
    debug_assert_eq!(rest.get(name), Some(&'['));
    let n = rest[name + 1..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
        .count();
    let end = name + n + 2;
    if n == 0
        || end > 8192
        || cur.i - base + end > m.end
        || rest[end - 1] != ']'
        || matches!(rest.get(end), Some('+' | '=' | '<' | '>'))
    {
        return None;
    }
    cur.push_word();
    db.put(2, cur.i, cur.ctx);
    cur.i += name;
    cur.push_nest(db, CTX_BRAX, "a[");
    db.put(2, cur.i, ATTR_GLOB);
    cur.i += 1;
    cur.record(db);
    db.put(2, cur.i, CTX_BRAX);
    cur.i += n;
    cur.record(db);
    db.put(2, cur.i, ATTR_GLOB);
    cur.i += 1;
    cur.pop_nest(db)
}

// Parse unambiguous case boundaries and for-loop headers. The normal word machinery
// preserves the subject and each pattern's sibling links.
fn compound_word(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    nounset: bool,
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;
    let c = chars[p];
    let h = m.hints[p];
    if cur.wb < 0 && matches!(c, ' ' | '\t' | '\n') {
        let len = chars[p..]
            .iter()
            .take_while(|ch| {
                matches!(ch, ' ' | '\t') || matches!(cur.ctx, CTX_CASE | CTX_FARGX3) && **ch == '\n'
            })
            .count();
        if len == 0 || p + len > m.end {
            return None;
        }
        // A newline ends the word list. Bash gives the entire run of
        // whitespace, including preceding spaces, the new context.
        if cur.ctx == CTX_FARGX3 && chars[p..p + len].contains(&'\n') {
            cur.ctx = CTX_CMDXD;
        }
        db.put(2, i, cur.ctx);
        cur.i += len;
        return Some(());
    }
    match cur.ctx {
        CTX_CASE if c == '#' && h.kind == b'c' => {
            db.used_comment = true;
            db.put(2, i, ATTR_COMMENT);
            cur.i += h.len;
        }
        CTX_CASE if c == '(' => {
            db.put(2, i, ATTR_GLOB);
            cur.ctx = CTX_CPATX;
            cur.i += 1;
        }
        CTX_FARGX1 if !nounset && (c.is_ascii_alphabetic() || c == '_') => {
            // A loop variable has global coloring without readvar's nounset error.
            let n = identifier_length(&chars[p..]);
            if p + n > m.end || !matches!(chars.get(p + n), Some(' ' | '\t')) {
                return None;
            }
            db.variable(&chars[p..p + n], i, Access::Read)?;
            cur.push_word();
            cur.i += n;
        }
        CTX_FARGX3 if c == ';' && !matches!(chars.get(p + 1), Some(';' | '&')) => {
            db.put(2, i, ATTR_DEL);
            cur.ctx = CTX_CMDXD;
            cur.i += 1;
        }
        CTX_FARGX3 if matches!(h.kind, b'o' | b'j' | b'q') => {
            cur.push_word();
            quoted_word(db, cur, h);
        }
        CTX_CARGX2 | CTX_FARGX2
            if p + 2 <= m.end
                && chars[p..p + 2] == ['i', 'n']
                && matches!(chars.get(p + 2), Some(' ' | '\t' | '\n')) =>
        {
            cur.push_word();
            db.put(2, i, cur.ctx);
            cur.i += 2;
        }
        CTX_CPATX0 if matches!(c, ')' | '|') => {
            db.put(2, i, ATTR_GLOB);
            cur.ctx = if c == ')' { CTX_CMDX } else { CTX_CPATX };
            cur.i += 1;
        }
        CTX_CPATX | CTX_CPATI | CTX_CARGX1 | CTX_CARGI1 | CTX_FARGX3 => {
            if c == '$' && !matches!(cur.ctx, CTX_CPATX | CTX_CPATI) {
                cur.push_word();
                return dollar(db, m, base, cur, nounset);
            }
            if c == '\'' && chars.get(p + 1) == Some(&'\'') && p + 2 <= m.end {
                cur.push_word();
                db.put(2, i, ATTR_QDEL);
                db.put(2, i + 1, ATTR_QDEL);
                cur.i += 2;
            } else if c == '\'' && h.kind == b'j' {
                cur.push_word();
                quoted_word(db, cur, h);
            } else if c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '*' | '?') {
                return word_piece(db, m, base, cur, cur.wb < 0);
            } else {
                return None;
            }
        }
        _ => return None,
    }
    Some(())
}

fn word_piece(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    wordstart: bool,
) -> Option<()> {
    let p = cur.i - base;
    let chars = &m.chars;
    let c = chars[p];
    if wordstart && (matches!(c, '#' | ']') || ambiguous_prefix(&chars[p..])) {
        return None;
    }
    let (len, color) = match c {
        ':' if chars.get(p + 1) != Some(&'~') => (1, None),
        '!' if matches!(chars.get(p + 1), None | Some(' ' | '\t' | '\n' | '=')) => (1, None),
        '*' | '?' if chars.get(p + 1) != Some(&'(') => {
            let uncolored = matches!(cur.ctx, CTX_VRHS | CTX_ARGVR | CTX_ARGER);
            (1, if uncolored { None } else { Some(ATTR_GLOB) })
        }
        '\\' if chars.get(p + 1).is_some() && chars[p + 1] != '\n' => (2, Some(ATTR_QESC)),
        _ if !m.word_specials.contains(&c) => (
            chars[p..]
                .iter()
                .take_while(|c| !m.word_specials.contains(c))
                .count(),
            None,
        ),
        _ => return None,
    };
    if p + len > m.end || matches!(chars.get(p + len), Some('<' | '>')) {
        return None;
    }
    if wordstart {
        cur.push_word();
    }
    db.put(2, cur.i, color.unwrap_or(cur.ctx));
    cur.i += len;
    Some(())
}
fn word_token(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    h: Hint,
    nounset: bool,
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let chars = &m.chars;
    let end = p + h.len;
    let inword = matches!(
        cur.ctx,
        CTX_ARGI
            | CTX_ARGVI
            | CTX_ARGEI
            | CTX_ARGQ
            | CTX_ARGVR
            | CTX_ARGER
            | CTX_VRHS
            | CTX_CONDI
            | CTX_VALI
            | CTX_CONDQ
            | CTX_VALQ
    );
    let wordstart = matches!(
        cur.ctx,
        CTX_ARGX | CTX_ARGVX | CTX_ARGEX | CTX_CONDX | CTX_VALX
    );
    if (inword || wordstart || cur.ctx == CTX_QUOT) && matches!(chars[p], '$' | '{') {
        if wordstart {
            cur.push_word();
        }
        return match chars[p] {
            '$' if cur.ctx != CTX_QUOT && chars.get(p + 1) == Some(&'\'') => {
                ansi_quote(db, &m.chars[p..m.end], cur)
            }
            '$' => dollar(db, m, base, cur, nounset),
            '{' if cur.ctx != CTX_QUOT => brace_list(db, m, base, cur),
            _ => None,
        };
    }
    match h.kind {
        b'a' if cur.wb < 0
            && (wordstart || matches!(cur.ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXV | CTX_CMDXT)) =>
        {
            if chars.get(end) == Some(&'~') {
                return None;
            }
            let mut namelen = h.len - 1;
            if chars[p + namelen - 1] == '+' {
                namelen -= 1;
            }
            let outer = cur.ctx;
            let assign = matches!(
                outer,
                CTX_ARGVX | CTX_ARGEX | CTX_CMDX | CTX_CMDX1 | CTX_CMDXV | CTX_CMDXT
            );
            let value_list = chars.get(end) == Some(&'(');
            if value_list && (!assign || end >= m.end) {
                return None;
            }
            if assign {
                db.variable(&chars[p..p + namelen], i, Access::Write)?;
            }
            cur.push_word();
            let inner = cur.ctx;
            cur.ctx = match inner {
                CTX_CMDI => CTX_VRHS,
                CTX_ARGVI => CTX_ARGVR,
                CTX_ARGEI => CTX_ARGER,
                CTX_ARGI => CTX_ARGQ,
                CTX_CONDI => CTX_CONDQ,
                CTX_VALI => CTX_VALQ,
                _ => return None,
            };
            if assign {
                cur.wt = ATTR_VAR;
                db.put(2, i + namelen, CTX_EXPR);
            } else {
                db.put(2, i, inner);
            }
            cur.i = base + end;
            if value_list {
                cur.push_nest(db, CTX_VALX, "none");
                db.put(2, cur.i, ATTR_DEL);
                cur.i += 1;
            }
        }
        b'j' | b'q' | b'o' if inword || wordstart => {
            if wordstart {
                cur.push_word();
            }
            quoted_word(db, cur, h);
        }
        b'w' if inword && cur.wb >= 0 => {
            db.put(2, i, cur.ctx);
            cur.i = base + end;
        }
        _ if inword || wordstart => return word_piece(db, m, base, cur, wordstart),
        _ => return None,
    }
    Some(())
}
// The canonical expression parser prioritizes names, then numbers, then
// one run of ordinary operator characters. Variable colors depend on live
// bindings, even for a name occurring inside an arithmetic expression.
fn arithmetic(db: &mut Store, m: &Model, base: usize, cur: &mut State) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let rest = &m.chars[p..];
    let c = rest[0];
    let ident = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    let (len, attr) = if c.is_ascii_alphabetic() || c == '_' {
        let len = rest.iter().take_while(|c| ident(c)).count();
        if p + len > m.end {
            return None;
        }
        db.variable(&rest[..len], i, Access::Arithmetic)?;
        cur.i += len;
        return Some(());
    } else if c.is_ascii_digit() {
        let len = if c == '0' && matches!(rest.get(1), Some('x' | 'X')) {
            2 + rest[2..]
                .iter()
                .take_while(|c| c.is_ascii_hexdigit())
                .count()
        } else {
            let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
            if rest.get(digits) == Some(&'#') {
                digits
                    + 1
                    + rest[digits + 1..]
                        .iter()
                        .take_while(|c| ident(c) || **c == '@')
                        .count()
            } else {
                digits
            }
        };
        (len, ATTR_VAR_NUMBER)
    } else if !m.expr_specials.contains(&c) {
        let len = rest
            .iter()
            .take_while(|c| !ident(c) && !m.expr_specials.contains(c))
            .count();
        (len, CTX_EXPR)
    } else if m.mixed && c == '!' && rest.get(1) == Some(&'=') {
        // '=' stops history expansion. Keep the separate operator row.
        (1, CTX_EXPR)
    } else if matches!(c, '(' | ')' | '[' | ']' | '}') {
        let nest = cur.nest as usize;
        let row = db.rows[3].get(&nest)?;
        let ty = row.split_ascii_whitespace().last()?;
        match (ty, c) {
            ("((" | "$((", ')') if rest.get(1) == Some(&')') && p + 2 <= m.end => {
                db.put(2, i, db.cell(2, nest));
                cur.i += 2;
                cur.pop_nest(db)?;
                return Some(());
            }
            ("((" | "expr-paren", '(') | ("$((" | "expr-paren-ax", '(') => {
                let nested = if matches!(ty, "((" | "expr-paren") {
                    "expr-paren"
                } else {
                    "expr-paren-ax"
                };
                cur.push_nest(db, CTX_EXPR, nested);
            }
            ("expr-paren" | "expr-paren-ax", ')') | ("v[", ']') => {
                db.put(2, i, CTX_EXPR);
                cur.i += 1;
                cur.pop_nest(db)?;
                return Some(());
            }
            ("((" | "$((" | "expr-paren" | "expr-paren-ax", '[' | ']' | '}') => (),
            ("v[", '(' | ')' | '}') => (),
            ("${" | "\"${", '}') => {
                db.put(2, i, db.cell(2, nest));
                cur.i += 1;
                cur.pop_nest(db)?;
                return Some(());
            }
            ("${" | "\"${", '(' | ')' | '[' | ']') => (),
            _ => return None,
        }
        (1, CTX_EXPR)
    } else {
        return None;
    };
    if p + len > m.end {
        return None;
    }
    db.put(2, i, attr);
    cur.i += len;
    Some(())
}
fn token(
    db: &mut Store,
    m: &Model,
    base: usize,
    cur: &mut State,
    count: &mut [i64; 2],
    nounset: bool,
) -> Option<()> {
    let i = cur.i;
    let p = i - base;
    let h = *m.hints.get(p)?;
    let end = p + h.len;
    let chars = &m.chars;
    if cur.wb < 0
        && matches!(
            cur.ctx,
            CTX_CMDX
                | CTX_CMDX1
                | CTX_ARGX
                | CTX_ARGVX
                | CTX_ARGEX
                | CTX_CMDXT
                | CTX_CMDXE
                | CTX_CMDXV
                | CTX_CMDXC
        )
        && chars.get(p..p + 2) == Some(&['\\', '\n'])
        && p + 2 <= m.end
    {
        db.put(2, i, cur.ctx);
        cur.i += 2;
        return Some(());
    }
    if cur.ctx == CTX_VALX && cur.wb < 0 && chars[p] == ')' && cur.can_pop(db) {
        db.put(2, i, ATTR_DEL);
        cur.i += 1;
        cur.pop_nest(db)?;
        return Some(());
    }
    if cur.ctx == CTX_EXPR && chars[p] == '$' {
        return dollar(db, m, base, cur, nounset);
    }
    if cur.ctx == CTX_EXPR {
        return arithmetic(db, m, base, cur);
    }
    if cur.wb < 0
        && matches!(
            cur.ctx,
            CTX_CMDX | CTX_CMDX1 | CTX_CMDXT | CTX_CMDXC | CTX_FARGX1
        )
        && chars.get(p..p + 2) == Some(&['(', '('])
        && p + 2 <= m.end
    {
        db.put(2, i, ATTR_DEL);
        cur.ctx = if cur.ctx == CTX_FARGX1 {
            CTX_CMDXD0
        } else if db.version >= 50200 {
            CTX_CMDXE
        } else {
            CTX_ARGX0
        };
        cur.push_nest(db, CTX_EXPR, "((");
        cur.i += 2;
        return Some(());
    }
    if m.mixed {
        if cur.wb < 0
            && matches!(
                cur.ctx,
                CTX_CMDX | CTX_CMDXV | CTX_ARGX | CTX_ARGVX | CTX_ARGEX | CTX_CMDXE
            )
            && p + 2 <= m.end
            && chars[p..p + 2] == [';', ';']
            && chars.get(p + 2) != Some(&'&')
        {
            db.put(2, i, ATTR_DEL);
            cur.ctx = CTX_CASE;
            cur.i += 2;
            return Some(());
        }
        if cur.ctx == CTX_CASE
            && h.kind == b'w'
            && chars[p..end] == ['e', 's', 'a', 'c']
            && matches!(chars.get(end), Some(' ' | '\t' | '\n') | None)
        {
            cur.ctx = CTX_CMDX;
        }
        if cur.wb < 0
            && matches!(
                cur.ctx,
                CTX_CMDX | CTX_CMDX1 | CTX_CMDXV | CTX_CMDXT | CTX_ARGVX | CTX_ARGEX
            )
        {
            let name = identifier_length(&chars[p..]);
            if name > 0 && chars.get(p + name) == Some(&'[') {
                return array_assignment(db, m, base, cur, name);
            }
        }
        if cur.ctx == CTX_CONDX
            && chars[p] == '['
            && matches!(&chars[p + 1..], ['"', ..] | ['$', '\'', ..])
        {
            cur.push_word();
            return expansions::bracket_expression(db, m, base, cur);
        }
        if matches!(cur.ctx, CTX_CONDX | CTX_CPATX) {
            let name = identifier_length(&chars[p..]);
            if name > 0 && chars.get(p + name) == Some(&'[') {
                return pattern_class(db, m, base, cur, name);
            }
        }
        if matches!(
            cur.ctx,
            CTX_FARGX1
                | CTX_FARGX2
                | CTX_FARGX3
                | CTX_CASE
                | CTX_CARGX1
                | CTX_CARGX2
                | CTX_CARGI1
                | CTX_CPATX
                | CTX_CPATX0
                | CTX_CPATI
        ) {
            return compound_word(db, m, base, cur, nounset);
        }
    }
    if cur.ctx == CTX_FNAMEX && (chars[p].is_ascii_alphanumeric() || chars[p] == '_') {
        return function_name(db, m, base, cur, count);
    }
    if cur.ctx == CTX_CONDX && matches!(chars[p], '|' | '&' | '=' | '(' | ')') {
        return condition_operator(db, m, base, cur, count);
    }
    if cur.wb < 0 && matches!(cur.ctx, CTX_CMDX | CTX_CMDX1 | CTX_CMDXT | CTX_CMDXV) {
        let before = *cur;
        if extended_command(db, m, base, cur, count).is_some() {
            return Some(());
        }
        // A handler which already opened a word cannot fall through to a
        // different interpretation. The caller rolls that attempt back.
        if cur.wb != before.wb || cur.i != before.i {
            return None;
        }
    }
    if h.kind == b'c' {
        db.used_comment = true;
    }
    if matches!(
        cur.ctx,
        CTX_CMDX
            | CTX_CMDX1
            | CTX_CMDXT
            | CTX_CMDXE
            | CTX_CMDXC
            | CTX_CMDXV
            | CTX_CMDXD
            | CTX_CMDXD0
    ) {
        if matches!(h.kind, b'w' | b'b' | b'd') {
            db.observed_words.insert(chars[p..end].iter().collect());
        }
    }
    if cur.ctx == CTX_QUOT && chars[p] != '$' {
        return quote_literal(db, m, base, cur);
    }
    if matches!(cur.ctx, CTX_PARAM | CTX_PWORD | CTX_PWORDR) && chars[p] == '}' && cur.can_pop(db) {
        let attr = db.cell(2, cur.nest as usize);
        if attr.is_empty() {
            return None;
        }
        db.put(2, i, attr);
        cur.i += 1;
        cur.pop_nest(db)?;
        return Some(());
    }
    if cur.ctx == CTX_PARAM {
        return parameter_operator(db, m, base, cur);
    }
    if matches!(cur.ctx, CTX_PWORD | CTX_PWORDR) {
        return parameter_word(db, m, base, cur, nounset);
    }
    if cur.wb < 0 && MODES.contains(&cur.ctx) {
        if let Some(e) = m.edge(p, cur.ctx) {
            let end = base + e.next;
            db.put(2, i, e.color);
            if e.quoted {
                if end > i + 2 {
                    db.put(2, i + 1, CTX_QUOT);
                }
                db.put(2, end - 1, ATTR_QDEL);
            }
            if e.word > 0 {
                db.put(
                    1,
                    end - 1,
                    format!(
                        "{} {} -1 {} - {}",
                        e.word,
                        end - i,
                        distance(end, cur.child),
                        db.cell(1, end - 1)
                    ),
                );
                cur.child = end as i64;
                cur.reset(db)?;
                changed_word(count, end);
            }
            cur.i = end;
            cur.ctx = e.ctx;
            cur.look = cur.look.max((base + e.look) as i64);
            return Some(());
        }
    }
    if matches!(h.kind, b'b' | b'd') {
        return compound(db, base, cur, count, h);
    }
    word_token(db, m, base, cur, h, nounset)
}
// The caller resumes Bash at the first unsupported token. A failed token
// or word-end transition may have updated local rows, so undo those writes
// before publishing the exact checkpoint that Bash must resume from.
fn step(
    db: &mut Store,
    m: &Model,
    base: usize,
    mut cur: State,
    nounset: bool,
) -> Option<(State, bool, [i64; 2])> {
    let start = cur.i;
    let mut count = [-1, -1];
    let mut pending = false;
    while cur.i - base < m.end {
        let mut old = cur;
        old.look = old.look.max(old.i as i64 + 1);
        cur.look = old.look;
        let old_count = count;
        let checkpoint = db.checkpoint();
        if token(db, m, base, &mut cur, &mut count, nounset).is_none() || cur.i - start > 8192 {
            db.rollback(checkpoint);
            count = old_count;
            cur = old;
            break;
        }
        db.put(0, old.i, old.stat());
        let before_endword = cur;
        let old_count = count;
        let checkpoint = db.checkpoint();
        let rest = m.chars.get(cur.i - base..).unwrap_or_default();
        if !cur.endword(db, rest, &mut count) {
            db.rollback(checkpoint);
            cur = before_endword;
            count = old_count;
            pending = true;
            break;
        }
    }
    if cur.i == start {
        return None;
    }
    Some((cur, pending, count))
}

fn number(s: &str) -> io::Result<usize> {
    s.parse().map_err(|_| err())
}
#[derive(Clone, Copy)]
struct Parent {
    brace: usize,
    name_end: usize,
}
fn word(s: &[char], at: usize, limit: usize) -> usize {
    let mut p = at;
    while p < limit && (s[p].is_ascii_alphanumeric() || "_./-:#".contains(s[p])) {
        p += 1;
    }
    p
}
fn parent_seed(parent: Option<Parent>, base: usize) -> (i64, i64, String) {
    match parent {
        None => (-1, -1, String::new()),
        Some(p) => (
            (base + p.brace) as i64,
            (base + p.name_end) as i64,
            format!(
                "{CTX_CMDXE} -1 -1 -1 {} -1 none cmd_brace",
                p.brace - p.name_end
            ),
        ),
    }
}

fn write_empty_cells(f: &mut impl Write, mut count: usize) -> io::Result<()> {
    const EMPTY: &[u8; 1024] = &[b'~'; 1024];
    while count != 0 {
        let n = count.min(EMPTY.len());
        f.write_all(&EMPTY[..n])?;
        count -= n;
    }
    Ok(())
}

fn write_frame(
    f: &mut impl Write,
    db: &Store,
    p: usize,
    tail: State,
    row: &str,
    pending: bool,
    [first, last]: [i64; 2],
) -> io::Result<()> {
    let n = tail.i - p;
    let spill = db.rows[2].get(&tail.i).map(String::as_str).unwrap_or("-");
    writeln!(
        f,
        "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
        n,
        tail.ctx,
        tail.wb,
        tail.wt,
        tail.nest,
        tail.child,
        tail.prev,
        tail.look,
        usize::from(pending),
        first,
        last,
        spill,
        usize::from(db.used_comment),
        db.resolved.len(),
        db.observed_words.len()
    )?;
    writeln!(f, "{row}")?;
    let mut names: Vec<_> = db.observed_words.iter().collect();
    names.sort();
    for name in names {
        writeln!(f, "{name}")?;
    }
    for (pos, name, access) in &db.resolved {
        writeln!(f, "{pos} {} {name}", *access as u8)?;
    }
    // A single NUL-terminated block per table preserves the validated
    // bytes for Bash. Each tilde terminates one cell, including empties.
    for tab in &db.rows {
        let mut cursor = p;
        for (&pos, value) in tab.range(p..tail.i) {
            write_empty_cells(f, pos - cursor)?;
            f.write_all(value.as_bytes())?;
            f.write_all(b"~")?;
            cursor = pos + 1;
        }
        write_empty_cells(f, tail.i - cursor)?;
        f.write_all(&[0])?;
    }
    f.write_all(b"end-rows-v1\0")?;
    f.flush()
}

pub(super) fn plan(args: &[&str]) -> io::Result<()> {
    let [directory, enc, special, quoted, limit, base, version, nounset, expr_specials, parameter_specials, replacement_specials, flags, external_variables @ ..] =
        args
    else {
        return Err(err());
    };
    let (limit, base) = (number(limit)?, number(base)?);
    if limit > MAX_CHARS || base > i32::MAX as usize - MAX_CHARS {
        return Err(err());
    }
    let mut text = String::new();
    io::stdin()
        .lock()
        .take((4 * MAX_CHARS + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > 4 * MAX_CHARS || text.chars().take(MAX_CHARS + 1).count() > MAX_CHARS {
        return Err(err());
    }
    let (chars, steps) = scan(&text, enc, special, quoted, limit)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    write_hints(&steps, limit, &mut output)?;
    let mut hints = vec![Hint::default(); limit];
    for (i, kind, _, len, look) in steps {
        hints[i] = Hint {
            kind: kind as u8,
            len,
            look,
        };
    }
    let mixed = flags.ends_with(":mixed");
    let m = Model {
        mixed,
        chars,
        hints,
        word_specials: special.chars().collect(),
        expr_specials: expr_specials.chars().collect(),
        brace_expansion: flags.contains('B'),
        parameter_specials: parameter_specials.chars().collect(),
        replacement_specials: replacement_specials.chars().collect(),
        end: limit,
    };
    let mut headers = Table::default();
    // Keep a 128-frame budget per 64 Ki characters of dirty text. The
    // input cap limits a plan to 512 disjoint frames.
    let frame_limit = 128 * limit.div_ceil(64 * 1024);
    let mut frame_count = 0;
    let mut previous_end = 0;
    let mut line = 0;
    let mut parent = None;
    let mut previous_word = None;
    let version = number(version)? as i64;
    let nounset = number(nounset)? as i64;
    // Newlines are cheap places to nominate a known grammar entry. A
    // syntactic-looking line inside a quote or here-document is harmless:
    // the live parser must match both its state and the parent brace.
    while line < limit && frame_count < frame_limit {
        let eol = line
            + m.chars[line..limit]
                .iter()
                .position(|c| *c == '\n')
                .unwrap_or(limit - line);
        let mut i = line;
        while i < eol && matches!(m.chars[i], ' ' | '\t') {
            i += 1;
        }
        let end = word(&m.chars, i, eol);
        let first: String = m.chars[i..end].iter().collect();
        let mut seeds = Vec::new();
        let mut next_parent = parent;
        if m.chars.get(i) == Some(&'}') && i == line {
            next_parent = None;
        }
        // At the start of the complete editor buffer, the command state and
        // empty sibling list are known without inferring a preceding line.
        if mixed && base == 0 && line == 0 {
            seeds.push((0, CTX_CMDX, None, 1, None));
        }
        if first == "function" && end < eol && matches!(m.chars[end], ' ' | '\t') {
            let mut n = end;
            while n < eol && matches!(m.chars[n], ' ' | '\t') {
                n += 1;
            }
            let ne = word(&m.chars, n, eol);
            if n < ne && !m.chars[i..eol].contains(&'}') {
                if let Some((_, _, brace)) = function_brace(&m.chars, ne, eol) {
                    next_parent = Some(Parent {
                        brace,
                        name_end: ne,
                    });
                }
            }
            seeds.push((end, CTX_FNAMEX, Some(end), 1, parent));
        } else if eol > line
            && i < end
            && end < limit
            && m.hints[i].kind == b'w'
            && m.hints[i].len == end - i
        {
            // Use the same command transition as the frame parser. A seed in
            // an impossible state can mask later usable starts in its range.
            if let Some(edge) = m.edge(i, CTX_CMDX) {
                let look = edge.look.saturating_sub(end).max(1);
                seeds.push((end, edge.ctx, Some(end), look, parent));
            }
        }
        if !first.is_empty() && first != "function" && !m.chars[i..eol].contains(&'}') {
            if let Some((left, after, brace)) = function_brace(&m.chars, end, eol) {
                if left < after {
                    next_parent = Some(Parent {
                        brace,
                        name_end: end,
                    });
                }
            }
        }
        // After a newline, the last completed word is often a known sibling.
        // This adds entry points for an assignment or [[ that lacks a leading
        // command name; unclosed commands or a different sibling never match.
        if seeds.is_empty() && i < eol {
            if let Some((child, ctx)) = previous_word {
                seeds.push((i, ctx, Some(child), 1, parent));
            }
        }
        if i < eol && m.chars[i] != '#' {
            let mut last = eol;
            while last > i && matches!(m.chars[last - 1], ' ' | '\t' | ';') {
                last -= 1;
            }
            let mut j = last;
            while j > i && m.chars[j - 1].is_ascii_alphabetic() {
                j -= 1;
            }
            let ctx = if matches!(
                &m.chars[j..last],
                ['t', 'h', 'e', 'n'] | ['e', 'l', 's', 'e'] | ['d', 'o']
            ) {
                CTX_CMDX1
            } else {
                CTX_CMDX
            };
            // A trailing control operator leaves the last word farther back.
            previous_word = match &m.chars[i..last] {
                [.., '&', '&'] | [.., '|', '|'] => None,
                _ => Some((last, ctx)),
            };
        }
        if let Some(p) = next_parent {
            if i <= p.brace && p.brace < eol {
                seeds.push((p.brace + 1, CTX_CMDX1, Some(p.brace + 1), 1, Some(p)));
            }
        }
        parent = next_parent;
        line = eol + 1;
        seeds.reverse();
        while let Some((start, ctx, child, look, outer)) = seeds.pop() {
            if frame_count >= frame_limit {
                break;
            }
            if start < previous_end || start >= limit {
                continue;
            }
            let (nest, prev, row) = parent_seed(outer, base);
            let p = base + start;
            let state = State {
                i: p,
                ctx,
                wb: -1,
                wt: -1,
                nest,
                child: child.map_or(-1, |at| (base + at) as i64),
                prev,
                look: (p + look) as i64,
            };
            let mut db = Store {
                version,
                saved_readers: flags.ends_with(":saved:mixed"),
                external_variables,
                ..Default::default()
            };
            if nest >= 0 {
                db.rows[3].insert(nest as usize, row.clone());
                db.rows[2].insert(nest as usize, ATTR_KEYWORD_BEGIN.to_string());
            }
            let Some((tail, pending, [first, last])) = step(&mut db, &m, base, state, nounset != 0)
            else {
                continue;
            };
            if db.rows[0].len() < 4 || tail.i - p < 12 {
                continue;
            }
            let id = p;
            let output_file = std::path::Path::new(directory).join(id.to_string());
            let mut f = io::BufWriter::new(File::create(output_file)?);
            write_frame(&mut f, &db, p, tail, &row, pending, [first, last])?;
            // Accepted frames are disjoint and ordered by start position.
            headers.push(start, state.stat());
            previous_end = tail.i - base;
            frame_count += 1;
            // At a top-level command boundary the next frame can reuse
            // the exact sibling distance, even in a long run of comments.
            if mixed
                && !pending
                && tail.ctx == CTX_CMDX
                && tail.wb < 0
                && tail.nest < 0
                && tail.prev < 0
                && tail.child >= base as i64
                && previous_end < limit
            {
                let look = (tail.look - tail.i as i64).max(1) as usize;
                let sibling = tail.child as usize - base;
                seeds.push((previous_end, CTX_CMDX, Some(sibling), look, None));
            }
        }
    }
    headers.output(limit, &mut output)?;
    output.write_all(b"done-templates-v2\0")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_readers_only_allow_the_two_stock_names() {
        let mut db = Store {
            external_variables: &["IFS", "BASH_REMATCH", "custom"],
            ..Default::default()
        };
        for (pos, name) in ["IFS", "BASH_REMATCH", "BASH_SOURCE", "custom"].iter().enumerate() {
            let chars: Vec<_> = name.chars().collect();
            db.saved_readers = false;
            assert!(db.variable(&chars, pos, Access::Read).is_none());
            db.saved_readers = true;
            assert_eq!(db.variable(&chars, pos, Access::Read).is_some(), pos < 2);
        }
    }

    #[test]
    fn case_pattern_keeps_the_identifier_and_bracket_in_one_step() {
        let chars: Vec<_> = "(vi_[xs]map:*)".chars().collect();
        let m = Model {
            mixed: true,
            end: chars.len(),
            hints: vec![Hint::default(); chars.len()],
            chars,
            word_specials: "[]:*)".chars().collect(),
            expr_specials: HashSet::new(),
            parameter_specials: HashSet::new(),
            replacement_specials: HashSet::new(),
            brace_expansion: true,
        };
        let start = State {
            i: 20,
            ctx: CTX_CASE,
            wb: -1,
            wt: -1,
            nest: -1,
            child: 18,
            prev: -1,
            look: 21,
        };
        let mut db = Store::default();
        let (tail, pending, range) = step(&mut db, &m, 20, start, false).unwrap();
        assert!(!pending);
        assert_eq!((tail.ctx, tail.i, range), (CTX_CMDX, 34, [33, 33]));
        assert!(db.cell(0, 24).is_empty());
        assert_eq!(
            db.cell(3, 24),
            format!("{CTX_CPATI} 3 {CTX_CPATX} -1 -1 6 none a[")
        );
        assert_eq!(db.cell(1, 27), "na[ 4 -1 -1 - ");
        assert_eq!(db.cell(1, 32), format!("{CTX_CPATI} 12 5 15 - "));
        // A dirty interval ending before ']' must resume before the name.
        let mut db = Store::default();
        let incomplete = Model { end: 7, ..m };
        let (tail, _, _) = step(&mut db, &incomplete, 20, start, false).unwrap();
        assert_eq!((tail.ctx, tail.i), (CTX_CPATX, 21));
        assert!(db.rows[3].is_empty());
    }

    #[test]
    fn indexed_assignment_requires_a_complete_subscript_and_equals() {
        let chars: Vec<_> = "arr[48+n]=".chars().collect();
        let m = Model {
            mixed: true,
            end: chars.len(),
            hints: vec![Hint::default(); chars.len()],
            chars,
            word_specials: HashSet::new(),
            expr_specials: "[]".chars().collect(),
            parameter_specials: HashSet::new(),
            replacement_specials: HashSet::new(),
            brace_expansion: true,
        };
        let start = State {
            i: 0,
            ctx: CTX_CMDX,
            wb: -1,
            wt: -1,
            nest: -1,
            child: -1,
            prev: -1,
            look: 1,
        };
        let mut db = Store::default();
        let (tail, pending, _) = step(&mut db, &m, 0, start, false).unwrap();
        assert!(!pending);
        assert_eq!((tail.ctx, tail.i), (CTX_CMDXV, 10));
        assert_eq!(db.cell(1, 8), "na[ 6 -1 -1 - ");
        assert_eq!(db.cell(1, 9), format!("{ATTR_VAR} 10 1 -1 - "));
        assert_eq!(db.resolved.len(), 2);
        let mut db = Store::default();
        let incomplete = Model { end: 9, ..m };
        assert!(step(&mut db, &incomplete, 0, start, false).is_none());
        assert!(db.resolved.is_empty() && db.rows.iter().all(|rows| rows.is_empty()));
    }

    #[test]
    fn failed_speculation_restores_overwritten_and_new_rows() {
        let mut store = Store::default();
        store.put(0, 9, "previous state");
        let checkpoint = store.checkpoint();
        store.put(0, 9, "candidate");
        store.variable(&['x'], 12, Access::Read).unwrap();
        store.put(2, 12, ATTR_ERR);
        store.rollback(checkpoint);
        assert_eq!(store.cell(0, 9), "previous state");
        assert!(!store.rows[2].contains_key(&12));
        assert!(store.resolved.is_empty());
    }

    #[test]
    fn parent_signature_uses_bash_character_offsets() {
        let p = Parent {
            brace: 12,
            name_end: 8,
        };
        let (brace, previous_word, row) = parent_seed(Some(p), 50);
        assert_eq!((brace, previous_word), (62, 58));
        assert_eq!(row, format!("{CTX_CMDXE} -1 -1 -1 4 -1 none cmd_brace"));
    }
}
