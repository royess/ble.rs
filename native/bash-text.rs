//! Text operations for the optional Bash loadable builtin.
use std::ffi::{c_char, CStr};
use std::ptr;

#[path = "src/label.rs"]
mod label;
#[path = "src/highlight.rs"]
#[allow(dead_code)] // The CLI also supports serialized tables.
pub(crate) mod highlight;
use highlight::{quoted_literal, transition_rows, tree_links, word_colors, word_plan};
#[path = "src/record.rs"]
mod record;

#[path = "src/layout.rs"]
#[allow(dead_code)] // The standalone width planner also uses this module.
pub(crate) mod layout;

#[path = "src/paste.rs"]
#[allow(dead_code)] // The CLI also supports conversion of buffered key codes.
pub(crate) mod paste;

#[allow(dead_code)] // Quoted fragments are still handled by the CLI.
mod simple {
    use std::fmt;
    use std::io::{self, Write};
    include!("src/syntax/batch.rs");

    // Below the CLI threshold accept one plain invocation with a single
    // multiline argument and optional trailing comment. Do not consume a
    // prefix of a short compound command or change how a later edit resumes.
    fn short_literal(text: &str, comments: bool) -> bool {
        let Some((prefix, rest)) = text.split_once('\'') else { return false };
        let Some((body, tail)) = rest.split_once('\'') else { return false };
        let tail = tail.trim_start_matches([' ', '\t', '\n']);
        prefix.ends_with([' ', '\t'])
            && prefix.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && prefix.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-./\t".contains(&b))
            && body.contains('\n')
            && (tail.is_empty() || comments && tail.starts_with('#') && !tail.contains('\n'))
    }

    pub(super) fn parse(text: &str, args: &[&str]) -> Option<(String, [Vec<u8>; 3])> {
        let [ctx, mode @ ..] = args else { return None };
        let limit = text.chars().count();
        if mode.len() < 14 || mode[..11].iter().chain([ctx]).any(|n| n.parse::<i16>().is_err())
            || limit < 1024 && !short_literal(text, mode[10] != "-1")
        {
            return None;
        }
        let mut batch = Batch {
            stat: Table::default(), tree: Table::default(), attr: Table::default(),
            start: 0, size: 0, limit, ctx: num(ctx).ok()?,
            child: -1, look: 1, first_word: -1, last_word: -1,
        };
        batch.simple(text, mode).ok()?;
        if batch.size < MIN_BATCH || limit < 1024 && batch.size != limit {
            return None;
        }
        let header = format!("syntax-v1 {} {} {} {} {} {}\0",
            batch.size, batch.ctx, batch.child, batch.look, batch.first_word, batch.last_word);
        // The destination already has a blank cell for every character.
        // Trailing empty cells need no writes.
        Some((header, [batch.stat.data, batch.tree.data, batch.attr.data]))
    }
}

/// # Safety
/// The adapter supplies argc stable C strings and a stable UTF-8 candidate.
/// save consumes the header and the three NUL-delimited tables synchronously.
#[no_mangle]
pub unsafe extern "C" fn ble_simple_batch(
    text: *const c_char, argc: usize, argv: *const *const c_char, ctx: *mut std::ffi::c_void,
    save: unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char, *const *const u8, *const usize) -> bool,
) -> i32 {
    // SAFETY: The borrowed Bash arguments stay live until the callback.
    let (text, args) = unsafe {
        (CStr::from_ptr(text).to_str(), std::slice::from_raw_parts(argv, argc))
    };
    let Ok(text) = text else { return 1 };
    if text.len() > 262144 { return 1; }
    let Ok(args) = args.iter().map(|&p| {
        // SAFETY: Each entry is a non-null Bash word.
        unsafe { CStr::from_ptr(p) }.to_str()
    }).collect::<Result<Vec<_>, _>>() else { return 1 };
    let Some((header, tables)) = simple::parse(text, &args) else { return 2 };
    let data = [0, 1, 2].map(|i| tables[i].as_ptr());
    let sizes = [0, 1, 2].map(|i| tables[i].len());
    // SAFETY: All four buffers are live and immutable through save.
    if unsafe { save(ctx, header.as_ptr().cast(), data.as_ptr(), sizes.as_ptr()) } { 0 } else { 1 }
}

/// Deliver the replay record even if validation or a later read failed.
/// Only a failure before opening the terminal can select another reader.
///
/// # Safety
/// The adapter owns an empty local scalar and must copy the NUL-terminated
/// packet into it synchronously. The wire format encodes embedded NULs.
#[no_mangle]
pub unsafe extern "C" fn ble_read_paste(
    with_codes: bool,
    dst: *mut std::ffi::c_void,
    save: unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char),
) -> i32 {
    let mut packet = Vec::new();
    let result = paste::read_terminal_into(with_codes, &mut packet);
    if packet.is_empty() {
        return 1;
    }
    packet.push(0);
    // SAFETY: The callback copies the packet before the vector is dropped.
    unsafe { save(dst, packet.as_ptr().cast()) };
    if result.is_ok() { 0 } else { 2 }
}

// Only the successful, complete text-only form has a numeric header
// followed immediately by a newline. "part" and "rest" stay with Bash.
fn paste_fields(packet: &mut [u8]) -> Option<(&[u8], &[u8], &[u8])> {
    const PREFIX: &[u8] = b"paste-raw-v2 ";
    let split = packet.iter().position(|&b| b == b'\n')?;
    let (header, body) = packet.split_at_mut(split + 1);
    let raw = header.strip_prefix(PREFIX)?.strip_suffix(b"\n")?;
    if raw.is_empty() || !raw.iter().all(|&b| b == b' ' || b.is_ascii_digit())
        || body.last() != Some(&0x1e)
    {
        return None;
    }
    header[split] = 0;
    *body.last_mut()? = 0;
    Some((header, &header[PREFIX.len()..], body))
}

/// # Safety
/// The caller owns an exclusive copy of a successful text-only packet,
/// with len bytes. The callback copies all three fields synchronously.
#[no_mangle]
pub unsafe extern "C" fn ble_unpack_paste(
    packet: *mut u8,
    len: usize,
    ctx: *mut std::ffi::c_void,
    save: unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char, *const c_char, *const c_char) -> bool,
) -> bool {
    // SAFETY: This is the private copy, never the live replay record.
    let bytes = unsafe { std::slice::from_raw_parts_mut(packet, len) };
    let Some((matched, raw, text)) = paste_fields(bytes) else { return false };
    // SAFETY: All three slices end in NUL and remain live through save.
    unsafe { save(ctx, matched.as_ptr().cast(), raw.as_ptr().cast(), text.as_ptr().cast()) }
}

/// Lay out a full paste, staging each cell in private Bash arrays.
/// The caller discards all four tables if any insertion fails.
///
/// # Safety
/// The adapter retains the text and argc argument strings throughout this
/// call. The callback must copy each NUL-terminated cell before returning,
/// and may only modify its private tables through the supplied context.
#[no_mangle]
pub unsafe extern "C" fn ble_layout_frame(
    text: *const c_char,
    size: usize,
    argv: *const *const c_char,
    argc: usize,
    context: *mut std::ffi::c_void,
    push: unsafe extern "C" fn(*mut std::ffi::c_void, usize, *const c_char) -> bool,
) -> bool {
    use std::ffi::OsString;
    if !(9..=2062).contains(&argc) || !(256..=262144).contains(&size) {
        return false;
    }
    // SAFETY: The adapter supplies live, immutable pointers as documented above.
    let (bytes, argv) = unsafe {
        (CStr::from_ptr(text).to_bytes(), std::slice::from_raw_parts(argv, argc))
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut args = Vec::with_capacity(argc);
    for &arg in argv {
        // SAFETY: Each element points to a retained Bash argument.
        let Ok(s) = (unsafe { CStr::from_ptr(arg) }).to_str() else {
            return false;
        };
        if s.len() > 64 {
            return false;
        }
        args.push(OsString::from(s));
    }
    let first = if args[0] == "--relative" {
        // Empty erase expands to a full row of blanks on every newline.
        if argc < 13 || args[3].is_empty() {
            return false;
        }
        4
    } else {
        0
    };
    if args[first + 5] != "0" {
        return false;
    }
    let mut output = Vec::new();
    if layout::write_frame(text, &args, &mut output).is_err() {
        return false;
    }
    let footer = format!("layout-v1:{size}\0");
    let Some(records) = output.strip_suffix(footer.as_bytes()) else {
        return false;
    };
    if records.last() != Some(&0) {
        return false;
    }
    let mut count = 0;
    for cell in records.split_inclusive(|&c| c == 0) {
        let table = count / size;
        // SAFETY: split_inclusive preserves each terminator. The backing buffer
        // is immutable until the callback has copied the last record.
        if table >= 4 || !unsafe { push(context, table, cell.as_ptr().cast()) } {
            return false;
        }
        count += 1;
    }
    count >= 3 * size
}

/// Encode a single completion in the same format as the standalone helper.
/// A short buffer or unsupported input rejects the entire batch.
///
/// # Safety
/// All three inputs must remain valid C strings during this call. The output
/// must be a separate, initialized and exclusively writable buffer of size cap.
#[no_mangle]
pub unsafe extern "C" fn ble_pack_file(
    name: *const c_char,
    word: *const c_char,
    prefix: *const c_char,
    out: *mut u8,
    cap: usize,
) -> bool {
    if name.is_null() || word.is_null() || prefix.is_null() || out.is_null() {
        return false;
    }
    // SAFETY: Bash owns the three stable strings and the adapter supplies
    // independent zero-initialized storage, reused only after this returns.
    let (name, word, prefix, mut dst) = unsafe {
        (
            CStr::from_ptr(name).to_bytes(),
            CStr::from_ptr(word).to_bytes(),
            CStr::from_ptr(prefix).to_bytes(),
            std::slice::from_raw_parts_mut(out, cap),
        )
    };
    record::write_packs(
        b"file",
        b"",
        prefix,
        std::iter::once((name, word)),
        true,
        &mut dst,
    )
    .is_ok()
}

// Count complete code points in chunks. A prefix of n bytes contains
// at most n characters, so each iteration can only advance toward the
// requested offset. Leave the small tail to the scalar iterator.
fn byte_offset(mut s: &str, mut offset: usize) -> usize {
    let len = s.len();
    while offset >= 128 && offset < s.len() {
        let mut end = offset;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        offset -= s[..end].chars().count();
        s = &s[end..];
    }
    if offset >= s.len() {
        return len;
    }
    len - s.len() + s.char_indices().nth(offset).map_or(s.len(), |(i, _)| i)
}

/// Return a pointer into the original NUL-terminated string, or null when
/// the bytes need the shell's locale-specific handling.
///
/// # Safety
/// `text` must remain a valid C string until the caller finishes copying
/// the suffix. The returned pointer borrows that string.
#[no_mangle]
pub unsafe extern "C" fn ble_utf8_tail(text: *const c_char, offset: usize) -> *const c_char {
    // SAFETY: The Bash adapter borrows an ordinary scalar. No Bash
    // callback or variable assignment runs during this call.
    let source = unsafe { CStr::from_ptr(text) };
    let Ok(s) = source.to_str() else {
        return ptr::null();
    };
    let at = byte_offset(s, offset);
    text.wrapping_add(at)
}

/// Return the start and byte length of a character-indexed word in valid UTF-8.
///
/// # Safety
/// `text` must remain a valid C string until the caller copies the word.
/// `size` must point to writable storage separate from the input.
#[no_mangle]
pub unsafe extern "C" fn ble_utf8_word(
    text: *const c_char,
    offset: usize,
    length: usize,
    size: *mut usize,
) -> *const c_char {
    // SAFETY: The adapter borrows the current scalar and passes its own size.
    let source = unsafe { CStr::from_ptr(text) };
    let Ok(s) = source.to_str() else {
        return ptr::null();
    };
    let start = byte_offset(s, offset);
    let end = start + byte_offset(&s[start..], length);
    // SAFETY: The caller supplies a writable size separate from the string.
    unsafe { *size = end - start };
    text.wrapping_add(start)
}

// Only canonical cells from the text layout can bypass Bash word splitting.
fn shifted_position(cell: &str, delta: i64, output: &mut [u8]) -> Option<()> {
    use std::io::Write;
    let (column, rest) = cell.split_once(' ')?;
    let (row, wrap) = rest.split_once(' ')?;
    fn decimal(s: &str) -> bool {
        !s.is_empty() && (s == "0" || !s.starts_with('0')) && s.bytes().all(|c| c.is_ascii_digit())
    }
    if !decimal(column) || !decimal(row) || !matches!(wrap, "0" | "1") {
        return None;
    }
    let row = row.parse::<i64>().ok()?.checked_add(delta)?;
    if row < 0 {
        return None;
    }
    let mut out = output;
    write!(out, "{column} {row} {wrap}\0").ok()
}

/// # Safety
/// The adapter supplies a valid input C string and a separate 64-byte output.
#[no_mangle]
pub unsafe extern "C" fn ble_shifted_position(
    cell: *const c_char,
    delta: i64,
    output: *mut [u8; 64],
) -> bool {
    let Ok(cell) = (unsafe { CStr::from_ptr(cell) }).to_str() else {
        return false;
    };
    shifted_position(cell, delta, unsafe { &mut *output }).is_some()
}

// Match exactly the standard is-simple, is-simple-noglob and slash-component
// expressions built by simple-word/update and get-rex_element. A replacement
// expression can capture an earlier token, even when it accepts the same word.
fn word_regex_slot(pattern: &[u8]) -> Option<u32> {
    const QUOTED: &[u8] = br#"^(\\.|'[^']*'|\$'([^'\]|\\.)*'|\$?"([^$"`\!]|\\.|"#;
    const PARAM: &[u8] = br#"\$([-*@#?$!0_]|[1-9][0-9]*|[_a-zA-Z][_a-zA-Z0-9]*)|\$\{(#?[-*@#?$!0]|[#!]?([1-9][0-9]*|[_a-zA-Z][_a-zA-Z0-9]*))\}"#;
    const SPECIAL: &[u8] = b" \t\n;|&()<>$\"`\\'^!]";
    // Separator detection wraps a whole word in an optional capture.
    // Only the matching stock separator suffixes may use that extra group.
    let wrapped = pattern.starts_with(b"^((");
    let rest = if wrapped {
        pattern.strip_prefix(b"^(")?.strip_prefix(&QUOTED[1..])?
    } else {
        pattern.strip_prefix(QUOTED)?
    };
    let rest = rest.strip_prefix(PARAM)?.strip_prefix(br#")*"|"#)?;
    if wrapped {
        let class = rest.strip_prefix(PARAM)?.strip_prefix(br"|\[[!^]|[^")?;
        let (sep, tail) = class.split_first()?;
        return match (*sep, tail.strip_prefix(SPECIAL)?) {
            (b':', b")+)?$") => Some(5),
            (b':', b")+)?[:]") => Some(6),
            (b',', b")+)?$") => Some(7),
            (b',', b")+)?[,]") => Some(8),
            _ => None,
        };
    }
    if let Some(end) = rest
        .strip_prefix(b"[^[?*")
        .and_then(|p| p.strip_prefix(SPECIAL))
    {
        return (end == b")+$").then_some(1);
    }
    let tail = rest.strip_prefix(PARAM)?;
    if tail.strip_prefix(b"|[^[?*").and_then(|p| p.strip_suffix(b")+$")) == Some(SPECIAL) {
        return Some(2);
    }
    let class = tail.strip_prefix(br"|\[[!^]|[^")?;
    if class.strip_prefix(SPECIAL) == Some(b")+$") {
        return Some(3);
    }
    let (sep, tail) = class.split_first()?;
    match (*sep, tail.strip_prefix(SPECIAL)?) {
        (b'/', b")+/?|^/" | b")+[/]?|^[/]") => Some(4),
        (b':', b")+[:]|^[:]") => Some(9),
        (b',', b")+[,]|^[,]") => Some(10),
        _ => None,
    }
}

fn standard_word_regex(pattern: &[u8]) -> bool {
    matches!(word_regex_slot(pattern), Some(1 | 3 | 4))
}

/// Reserve one bounded cache slot per supported stock grammar.
/// Zero requests the original Bash matcher.
///
/// # Safety
/// The caller retains the NUL-terminated expression for this call.
#[no_mangle]
pub unsafe extern "C" fn ble_word_regex_slot(pattern: *const c_char) -> u32 {
    // SAFETY: The adapter passes a live argument owned by Bash.
    word_regex_slot(unsafe { CStr::from_ptr(pattern) }.to_bytes()).unwrap_or(0)
}

// In these repeated expressions group one is the last token, and the nested
// groups refer to the last participating alternatives. Plain single quotes
// have no nested group. No parameter alternative participates in a literal.
#[derive(Debug, PartialEq)]
enum QuotedSubject {
    Suffix(usize),
    Single { opening: usize, last_atom: usize },
}

fn literal_char(c: char) -> bool {
    !c.is_ascii_control() || matches!(c, '\t' | '\n' | '\r')
}

fn quoted_subject(word: &[u8]) -> Option<QuotedSubject> {
    if word.len() < 16384 {
        return None;
    }
    let mut chars = std::str::from_utf8(word).ok()?.char_indices();
    let mut last_double = None;
    let mut last_ansi = None;
    let mut last_piece = 0;
    let mut last_atom = 0;
    while let Some((begin, opener)) = chars.next() {
        last_piece = begin;
        let (quote, ansi) = match opener {
            '$' if chars.next()?.1 == '\'' => ('\'', true),
            '\'' | '"' => (opener, false),
            _ => return None,
        };
        let mut nonempty = false;
        loop {
            let (offset, c) = chars.next()?;
            if c == quote {
                break;
            }
            if !literal_char(c) || quote == '"' && matches!(c, '$' | '`' | '!') {
                return None;
            }
            last_atom = offset;
            nonempty = true;
            if c == '\\' && (ansi || quote == '"') && !literal_char(chars.next()?.1) {
                return None;
            }
        }
        if nonempty {
            if ansi {
                last_ansi = Some(last_piece);
            } else if quote == '"' {
                last_double = Some(last_piece);
            }
        }
    }
    if last_piece == 0 {
        let opening = if word[0] == b'$' { 2 } else { 1 };
        return Some(QuotedSubject::Single { opening, last_atom });
    }
    let start = last_piece
        .min(last_double.unwrap_or(last_piece))
        .min(last_ansi.unwrap_or(last_piece));
    (start > word.len() / 2).then_some(QuotedSubject::Suffix(start))
}

/// Return a shorter subject for a supported POSIX ERE, or a null pointer.
///
/// # Safety
/// Both inputs must remain valid C strings through the match. The caller
/// supplies a separate writable nine-byte sample that also lives through it.
#[no_mangle]
pub unsafe extern "C" fn ble_quoted_match_subject(
    word: *const c_char,
    pattern: *const c_char,
    sample: *mut [u8; 9],
) -> *const c_char {
    // SAFETY: The adapter inspects passive shell bindings and retains the input.
    let pattern = unsafe { CStr::from_ptr(pattern) }.to_bytes();
    if !standard_word_regex(pattern) {
        return ptr::null();
    }
    let bytes = unsafe { CStr::from_ptr(word) }.to_bytes();
    match quoted_subject(bytes) {
        Some(QuotedSubject::Suffix(start)) => word.wrapping_add(start),
        Some(QuotedSubject::Single { opening, last_atom }) => {
            // The entire token is group one. Its nested repetitions can
            // only capture the final literal or escape. Let the same ERE
            // match that atom between the original opening and closing quotes.
            // SAFETY: The caller supplied nine bytes: two opening bytes, a
            // backslash, a four-byte scalar, the closing quote and a NUL.
            let sample = unsafe { &mut *sample };
            let end = opening + bytes.len() - last_atom;
            sample[..opening].copy_from_slice(&bytes[..opening]);
            sample[opening..end].copy_from_slice(&bytes[last_atom..]);
            sample[end] = 0;
            sample.as_ptr().cast()
        }
        None => ptr::null(),
    }
}

// Only one shell word, with no splitting or path expansion. A bare
// reference is accepted by the adapter only for the zero-field case.
#[derive(Debug, PartialEq)]
enum Operand<'a> {
    Literal(&'a [u8]),
    Quoted(&'a [u8]),
    Bare(&'a [u8]),
    QuotedUpper(&'a [u8]),
    QuotedPositional(&'a [u8]),
}

fn operand(word: &[u8]) -> Option<Operand<'_>> {
    if !word.is_empty() && word.iter().all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(c)) {
        return Some(Operand::Literal(word));
    }
    if let [b'\'', inner @ .., b'\''] = word {
        return (!inner.contains(&b'\'')).then_some(Operand::Literal(inner));
    }
    let (name, quoted) = match word {
        [b'"', b'$', name @ .., b'"'] => (name, true),
        [b'$', name @ ..] => (name, false),
        _ => return None,
    };
    // Only the grouped painter can confirm the absence of positional
    // arguments and distinguish zero fields ("$@") from one empty field.
    if quoted && matches!(name, [b'1'..=b'9' | b'@']) {
        return Some(Operand::QuotedPositional(name));
    }
    if quoted && matches!(name.first(), Some(b'A'..=b'Z'))
        && name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
    {
        return Some(Operand::QuotedUpper(name));
    }
    if !matches!(name.first(), Some(b'a'..=b'z' | b'_'))
        || !name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
        || name == b"_"
        || name.starts_with(b"__ble_")
    {
        return None;
    }
    Some(if quoted { Operand::Quoted(name) } else { Operand::Bare(name) })
}

// Only validated identifiers can be inserted into the evaluator's script.
// Never interpolate a parameter value. Preserve first-occurrence order.
fn declarations(names: &[&[u8]]) -> Option<Vec<u8>> {
    let mut result = b"declare IFS=' \t\n'".to_vec();
    for (i, &name) in names.iter().enumerate() {
        if !matches!(name.first(), Some(b'a'..=b'z' | b'_'))
            || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
            || name == b"_"
            || name.starts_with(b"__ble_")
            || name.starts_with(b"_ble_local_")
        {
            return None;
        }
        if !names[..i].contains(&name) {
            result.extend_from_slice(b"\ndeclare ");
            result.extend_from_slice(name);
            result.extend_from_slice(b"; builtin unset -v ");
            result.extend_from_slice(name);
        }
    }
    result.push(0);
    Some(result)
}

/// # Safety
/// The adapter supplies count live C strings and a disjoint writable
/// output buffer of cap bytes. Copy only a complete, terminated script.
#[no_mangle]
pub unsafe extern "C" fn ble_word_declarations(
    names: *const *const c_char,
    count: usize,
    out: *mut u8,
    cap: usize,
) -> bool {
    if count > 32 {
        return false;
    }
    let names: Vec<_> = unsafe { std::slice::from_raw_parts(names, count) }
        .iter()
        .map(|&p| unsafe { CStr::from_ptr(p) }.to_bytes())
        .collect();
    let Some(script) = declarations(&names) else { return false };
    if script.len() > cap {
        return false;
    }
    unsafe { ptr::copy_nonoverlapping(script.as_ptr(), out, script.len()) };
    true
}

/// Decode a complete quoted literal with the same rules as the CLI.
///
/// # Safety
/// The input is a stable C string. The adapter supplies an independent,
/// initialized output buffer of cap bytes, including room for the NUL.
#[no_mangle]
pub unsafe extern "C" fn ble_quoted_literal(word: *const c_char, out: *mut u8, cap: usize) -> bool {
    // SAFETY: Both buffers are live and disjoint for the duration of this call.
    let (word, out) = unsafe {
        (CStr::from_ptr(word).to_str(), std::slice::from_raw_parts_mut(out, cap))
    };
    let Some(value) = word.ok().and_then(quoted_literal::double_quoted_literal) else {
        return false;
    };
    if value.len() >= cap {
        return false;
    }
    out[..value.len()].copy_from_slice(value.as_bytes());
    out[value.len()] = 0;
    true
}

/// Copy the literal or parameter name into independent adapter storage.
/// Return 1 for a literal, 2 for a quoted name, 3 for a bare name,
/// 4 for a quoted uppercase name, 5 for a quoted positional parameter,
/// or 0 when the original Bash evaluator is required.
///
/// # Safety
/// The input is a stable C string. The caller supplies a disjoint,
/// initialized buffer of cap bytes, including room for a terminator.
#[no_mangle]
pub unsafe extern "C" fn ble_word_operand(word: *const c_char, out: *mut u8, cap: usize) -> i32 {
    // SAFETY: Both buffers are live for this call and do not overlap.
    let (word, out) = unsafe {
        (CStr::from_ptr(word).to_bytes(), std::slice::from_raw_parts_mut(out, cap))
    };
    let (kind, value) = match operand(word) {
        Some(Operand::Literal(value)) => (1, value),
        Some(Operand::Quoted(name)) => (2, name),
        Some(Operand::Bare(name)) => (3, name),
        Some(Operand::QuotedUpper(name)) => (4, name),
        Some(Operand::QuotedPositional(name)) => (5, name),
        None => return 0,
    };
    if value.len() >= cap {
        return 0;
    }
    out[..value.len()].copy_from_slice(value);
    out[value.len()] = 0;
    kind
}

// A template row is "offset mode name". Keep the name as a suffix of
// the original cell so Bash can look up its live binding without a copy.
fn template_query(row: &[u8], start: usize, end: usize) -> Option<(usize, u8, &[u8])> {
    let split = row.iter().position(|&b| b == b' ')?;
    let digits = &row[..split];
    if !(1..=10).contains(&split)
        || (split > 1 && digits[0] == b'0')
        || !digits.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let offset = std::str::from_utf8(digits).ok()?.parse().ok()?;
    let [mode @ b'0'..=b'3', b' ', name @ ..] = &row[split + 1..] else {
        return None;
    };
    if !(start..end).contains(&offset) || *mode == b'3' && name.len() > end - offset {
        return None;
    }
    let special = name.len() == 1 && b"-*@#?$!0123456789".contains(&name[0]);
    if !special
        && (!matches!(name.first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
            || !name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_'))
    {
        return None;
    }
    Some((offset, mode - b'0', name))
}

/// # Safety
/// The adapter keeps the NUL-terminated row alive while using the returned
/// suffix and supplies separate writable offset and mode slots.
#[no_mangle]
pub unsafe extern "C" fn ble_template_query(
    row: *const c_char,
    start: usize,
    end: usize,
    offset: *mut usize,
    mode: *mut u8,
) -> *const c_char {
    let bytes = unsafe { CStr::from_ptr(row) }.to_bytes();
    let Some((pos, kind, name)) = template_query(bytes, start, end) else {
        return ptr::null();
    };
    unsafe {
        *offset = pos;
        *mode = kind;
    }
    name.as_ptr().cast()
}

// Mirror ble/syntax/highlight/vartype for passive scalars. The adapter
// only needs the first byte of the value, even for a pasted source buffer.
// Bash handles arithmetic expression matching and braced lookahead.
#[no_mangle]
pub extern "C" fn ble_scalar_face(
    mode: u8,
    set: bool,
    nonempty: bool,
    exported: bool,
    readonly: bool,
    integer: bool,
    nounset: bool,
) -> *const c_char {
    let face: &[u8] = if mode > 3 || mode == 2 && nonempty {
        return ptr::null();
    } else if !set {
        match mode {
            1 => b"_ble_attr_VAR_NEW\0",
            3 => return ptr::null(),
            _ if nounset => b"_ble_attr_ERR\0",
            _ => b"_ble_attr_VAR_UNSET\0",
        }
    } else if exported {
        b"_ble_attr_VAR_EXPORT\0"
    } else if readonly {
        b"_ble_attr_VAR_READONLY\0"
    } else if integer {
        b"_ble_attr_VAR_NUMBER\0"
    } else if nonempty {
        b"_ble_attr_VAR\0"
    } else if mode == 3 {
        return ptr::null();
    } else {
        b"_ble_attr_VAR_EMPTY\0"
    };
    face.as_ptr().cast()
}

type ReadCell = unsafe extern "C" fn(*mut std::ffi::c_void, usize, i64) -> *const c_char;
type WriteCell = unsafe extern "C" fn(*mut std::ffi::c_void, i64, *const c_char) -> bool;

// The adapter keeps the source cells alive and writes only to a separate
// staging array for the lifetime of each paint operation.
struct PaintTables {
    ctx: *mut std::ffi::c_void,
    read: ReadCell,
    write: WriteCell,
}

// After the shell verifies stock painters, combine references that need
// no expansion. Conditions have one default run. Assignment colors also
// encode the width of NAME=, except for an entirely empty RHS.
fn merge_operands(rows: &[&str], passive: impl Fn(&str, bool) -> bool) -> Option<Vec<String>> {
    use std::collections::BTreeMap;
    use std::fmt::Write;

    let mut batches = BTreeMap::<(usize, &str), Vec<usize>>::new();
    let mut keep = Vec::new();
    for &row in rows {
        let Some(assignment) = row.strip_prefix("= ") else {
            keep.push(row.to_owned());
            continue;
        };
        let (width, rest) = assignment.split_once(' ')?;
        let width = width.parse::<usize>().ok()?;
        let (word, ends) = rest.split_once(' ')?;
        let key = if word == "!" && width != 0 {
            (1, "!")
        } else if word.strip_prefix('$').is_some_and(|s| {
            s.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && passive(s, width != 0)
        }) {
            if width == 0 { (0, "*") } else { (width, "$-") }
        } else {
            keep.push(row.to_owned());
            continue;
        };
        let positions = batches.entry(key).or_default();
        for end in ends.split(' ') {
            positions.push(end.parse::<usize>().ok().filter(|&n| n != 0)?);
        }
    }
    if keep.len() + batches.len() >= rows.len() { return None; }
    let mut result = Vec::with_capacity(keep.len() + batches.len());
    for ((width, marker), mut positions) in batches {
        positions.sort_unstable();
        let mut row = format!("= {width} {marker}");
        for end in positions {
            write!(row, " {end}").ok()?;
        }
        result.push(row);
    }
    result.extend(keep);
    Some(result)
}

/// # Safety
/// read borrows live group rows and write copies into a separate array.
/// passive inspects a NUL-terminated name without retaining it.
#[no_mangle]
pub unsafe extern "C" fn ble_merge_operands(
    ctx: *mut std::ffi::c_void, len: i64, start: i64, read: ReadCell, write: WriteCell,
    passive: unsafe extern "C" fn(*const c_char, bool) -> bool,
) -> bool {
    if !(1..=262144).contains(&len) || !(1..len).contains(&start) { return false; }
    let tables = PaintTables { ctx, read, write };
    let rows: Vec<_> = tables.tree_cells(len).collect();
    if rows.len() != len as usize { return false; }
    let Some(merged) = merge_operands(&rows[start as usize..], |name, assignment| {
        let Ok(name) = std::ffi::CString::new(name) else { return false };
        // SAFETY: The name stays live through the descriptor check.
        unsafe { passive(name.as_ptr(), assignment) }
    }) else { return false };
    for (index, row) in rows[..start as usize].iter().copied().chain(merged.iter().map(String::as_str)).enumerate() {
        let Ok(row) = std::ffi::CString::new(row) else { return false };
        // SAFETY: This only populates the adapter's private output.
        if !unsafe { write(ctx, index as i64, row.as_ptr()) } { return false; }
    }
    true
}

/// Apply a resolved color to pending leaves of one literal group.
/// In quoted mode the descriptor is "kind width". The quote child shares
/// the same end, so only the outer node can receive the default face.
///
/// # Safety
/// The adapter keeps both strings stable. Each cell stays valid through
/// the next read, and the writer copies its argument before returning.
#[no_mangle]
pub unsafe extern "C" fn ble_paint_group(
    ctx: *mut std::ffi::c_void,
    len: i64,
    ends: *const c_char,
    color: *const c_char,
    quoted: bool,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    let Ok(ends) = unsafe { CStr::from_ptr(ends) }.to_str() else {
        return false;
    };
    let attr = unsafe { CStr::from_ptr(color) }.to_bytes();
    let shape = if quoted {
        let Ok(spec) = std::str::from_utf8(attr) else { return false };
        let Some((kind, width)) = spec.split_once(' ') else { return false };
        if ![kind, width].iter().all(|s| {
            (1..=9).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit()) && !s.starts_with('0')
        }) {
            return false;
        }
        Some((format!("{spec} 0 "), format!(" - nnone {width} -1 -1 -")))
    } else { None };
    if !quoted && (attr.is_empty()
        || attr.len() > 4096
        || !attr.iter().all(|b| matches!(b, b'0'..=b'9' | b'd' | b'm' | b':' | b',' | b'$')))
    {
        return false;
    }
    // Validate all locations before changing a cell. The helper emits
    // increasing, one-based tree ends without leading zeroes.
    let mut positions = Vec::new();
    let mut previous = 0;
    for field in ends.split(' ') {
        let Ok(end) = field.parse::<i64>() else { return false };
        if end <= previous || end > len || !matches!(field.as_bytes().first(), Some(b'1'..=b'9')) {
            return false;
        }
        positions.push(end - 1);
        previous = end;
    }
    let mut buffer = Vec::new();
    for pos in positions {
        // SAFETY: The adapter only supplies a dense, ordinary tree.
        let cell = unsafe { read(ctx, 0, pos) };
        if cell.is_null() {
            return false;
        }
        let bytes = unsafe { CStr::from_ptr(cell) }.to_bytes();
        let entry = bytes.strip_suffix(b" ").unwrap_or(bytes);
        buffer.clear();
        if let Some((head, tail)) = &shape {
            let Some(links) = entry.strip_suffix(tail.as_bytes()) else { continue };
            let Some(sibling) = links.strip_prefix(head.as_bytes()) else { continue };
            if sibling != b"-1" && (sibling.is_empty() || !sibling.iter().all(u8::is_ascii_digit)) {
                continue;
            }
            buffer.extend_from_slice(links);
            buffer.extend_from_slice(b" d");
            buffer.extend_from_slice(&tail.as_bytes()[2..]);
        } else {
            let Some(prefix) = entry.strip_suffix(b" -") else { continue };
            buffer.extend_from_slice(prefix);
            buffer.push(b' ');
            buffer.extend_from_slice(attr);
        }
        buffer.push(0);
        // No borrow of the old cell survives the overwrite.
        if !unsafe { write(ctx, pos, buffer.as_ptr().cast()) } {
            return false;
        }
    }
    true
}

/// Group literal words using the same planner as the external helper.
///
/// # Safety
/// The adapter keeps text, twelve arguments and the two dense input arrays
/// alive until return. Each output row is copied to a separate staging array.
#[no_mangle]
pub unsafe extern "C" fn ble_literal_groups(
    ctx: *mut std::ffi::c_void,
    len: i64,
    text: *const c_char,
    argv: *const *const c_char,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    if !(1..=4_194_304).contains(&len) || text.is_null() || argv.is_null() {
        return false;
    }
    let Ok(text) = unsafe { CStr::from_ptr(text) }.to_str() else { return false };
    let mut args = [""; 12];
    for (slot, &arg) in args.iter_mut().zip(unsafe { std::slice::from_raw_parts(argv, 12) }) {
        if arg.is_null() {
            return false;
        }
        let Ok(value) = unsafe { CStr::from_ptr(arg) }.to_str() else { return false };
        *slot = value;
    }
    let [mode, kinds @ ..] = args;
    if !matches!(mode, "default" | "files" | "files-paths" | "check-missing" | "check-missing-paths")
        || kinds.iter().any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let tables = PaintTables { ctx, read, write };
    let mut attrs = Vec::with_capacity(len as usize);
    for i in 0..len {
        let Some(cell) = tables.cell(1, i) else { return false };
        let Ok(attr) = std::str::from_utf8(cell) else { return false };
        if attr.contains('\n') {
            return false;
        }
        attrs.push(attr);
    }
    let mut rows = Vec::new();
    let [cmd, arg, cond, func, val, var, argv, syntax @ ..] = kinds;
    if highlight::group_cells(
        text, tables.tree_cells(len), &attrs, [cmd, arg, cond, func, val, var, argv],
        &syntax, mode, true, true, &mut rows,
    ).is_err() {
        return false;
    }
    for (i, row) in rows.split_inclusive_mut(|b| *b == b'\n').enumerate() {
        let Some(last) = row.last_mut() else { return false };
        if *last != b'\n' {
            return false;
        }
        *last = 0;
        // SAFETY: The row now ends in NUL and the writer copies it.
        if !unsafe { write(ctx, i as i64, row.as_ptr().cast()) } {
            return false;
        }
    }
    !rows.is_empty()
}

/// Read live tree cells and stage the same records as the CLI. A valid
/// indexed scan with too few matches succeeds with an empty destination.
///
/// # Safety
/// The adapter holds the text, kind strings and tree cells stable during
/// the call. The writer copies each record into separate staging arrays.
#[no_mangle]
pub unsafe extern "C" fn ble_word_plan(
    ctx: *mut std::ffi::c_void,
    len: i64,
    text: *const c_char,
    argc: usize,
    argv: *const *const c_char,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    if !(1..=4_194_304).contains(&len) || text.is_null() || argv.is_null() || !matches!(argc, 1 | 5) {
        return false;
    }
    let Ok(text) = unsafe { CStr::from_ptr(text) }.to_str() else { return false };
    let mut kinds = Vec::with_capacity(argc);
    for &arg in unsafe { std::slice::from_raw_parts(argv, argc) } {
        if arg.is_null() {
            return false;
        }
        let Ok(kind) = unsafe { CStr::from_ptr(arg) }.to_str() else { return false };
        if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        kinds.push(kind);
    }
    let tables = PaintTables { ctx, read, write };
    let cells = tables.tree_cells(len);
    let mut rows = Vec::new();
    if argc == 1 {
        let cells: Vec<_> = cells.collect();
        match word_plan::indexed_words(text, &cells, len as usize, kinds[0], &mut rows) {
            Ok(false) => return true,
            Err(_) => return false,
            Ok(true) => {}
        }
    } else if word_plan::command_data(text, cells, len as usize, &kinds, &mut rows).is_err() {
        return false;
    }
    for (i, row) in rows.split_inclusive(|b| *b == 0).enumerate() {
        // SAFETY: Each complete record ends in NUL and the writer copies it.
        if row.last() != Some(&0) || !unsafe { write(ctx, i as i64, row.as_ptr().cast()) } {
            return false;
        }
    }
    true
}

/// Build the two index rows without expanding the tree into shell words.
///
/// # Safety
/// The adapter holds table zero and its NUL-terminated cells stable for
/// the entire scan. The writer copies into an independent staging array.
#[no_mangle]
pub unsafe extern "C" fn ble_tree_links(
    ctx: *mut std::ffi::c_void,
    len: i64,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    if !(1..=4_194_304).contains(&len) {
        return false;
    }
    let tables = PaintTables { ctx, read, write };
    // A missing or invalid cell truncates the stream. The shared scanner
    // requires exactly len rows and rejects it before emitting any output.
    let cells = tables.tree_cells(len);
    let mut rows = Vec::new();
    if tree_links::node_links(cells, len as usize, &mut rows).is_err() {
        return false;
    }
    for (i, row) in rows.split_inclusive_mut(|b| *b == b'\n').enumerate() {
        row[row.len() - 1] = 0;
        // SAFETY: Each line now ends in NUL and the writer copies it.
        if !unsafe { write(ctx, i as i64, row.as_ptr().cast()) } {
            return false;
        }
    }
    true
}

/// # Safety
/// The adapter keeps the tree cells stable until return and copies each
/// temporary NUL-terminated color into a separate array.
#[no_mangle]
pub unsafe extern "C" fn ble_word_colors(
    ctx: *mut std::ffi::c_void,
    len: i64,
    first: i64,
    last: i64,
    begin: i64,
    end: i64,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    if !(1..=4_194_304).contains(&len)
        || !(0..=last).contains(&first)
        || last > len
        || !(0..=end).contains(&begin)
        || end > len
    {
        return false;
    }
    let tables = PaintTables { ctx, read, write };
    let cells: Vec<_> = tables.tree_cells(len).collect();
    if cells.len() != len as usize {
        return false;
    }
    let range = begin as usize..end as usize;
    let Ok(colors) = word_colors::render(&cells, first as usize..=last as usize, range) else {
        return false;
    };
    let mut buffer = Vec::new();
    for i in begin..end {
        buffer.clear();
        buffer.extend_from_slice(colors[i as usize].as_bytes());
        buffer.push(0);
        // SAFETY: The writer copies this terminated buffer before returning.
        if !unsafe { write(ctx, i, buffer.as_ptr().cast()) } {
            return false;
        }
    }
    true
}

impl PaintTables {
    fn tree_cells(&self, len: i64) -> impl Iterator<Item = &str> {
        (0..len).map_while(|i| {
            let cell = self.cell(0, i)?;
            if cell.contains(&b'\n') {
                return None;
            }
            std::str::from_utf8(cell).ok()
        })
    }

    fn cell(&self, layer: usize, index: i64) -> Option<&[u8]> {
        let raw = unsafe { (self.read)(self.ctx, layer, index) };
        (!raw.is_null()).then(|| unsafe { CStr::from_ptr(raw) }.to_bytes())
    }

    fn color<'a>(&'a self, index: i64, mut previous: &'a [u8]) -> Option<&'a [u8]> {
        for layer in 0..3 {
            let value = self.cell(layer, index)?;
            if !value.is_empty() {
                // Spaces and newlines delimit cells in the CLI protocol.
                if value.len() > 18 || !value.iter().all(u8::is_ascii_digit) {
                    return None;
                }
                previous = value;
            }
        }
        Some(previous)
    }

    fn paint(&self, index: i64, style: i64, buffer: &mut Vec<u8>) -> bool {
        let (Some(sgr), Some(glyph)) = (self.cell(3, style), self.cell(4, index)) else {
            return false;
        };
        let Some(size) = sgr
            .len()
            .checked_add(glyph.len())
            .and_then(|n| n.checked_add(1))
        else {
            return false;
        };
        buffer.clear();
        if sgr.is_empty() || buffer.try_reserve(size).is_err() {
            return false;
        }
        buffer.extend_from_slice(sgr);
        buffer.extend_from_slice(glyph);
        buffer.push(0);
        unsafe { (self.write)(self.ctx, index, buffer.as_ptr().cast()) }
    }
}

/// Expand parser attributes, carrying the last face through empty cells.
///
/// # Safety
/// Palette must point to count valid C string pointers. Read must return
/// immutable C strings or null. Write must copy into independent storage.
#[no_mangle]
pub unsafe extern "C" fn ble_paint_attributes(
    ctx: *mut std::ffi::c_void,
    len: i64,
    palette: *const *const c_char,
    count: usize,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    let palette = unsafe { std::slice::from_raw_parts(palette, count) };
    let tables = PaintTables { ctx, read, write };
    let mut color = b"0\0".as_ptr().cast();
    for i in 0..len {
        let Some(attr) = tables.cell(0, i) else {
            return false;
        };
        if !attr.is_empty() {
            if attr.len() > 3
                || !attr.iter().all(u8::is_ascii_digit)
                || (attr.len() > 1 && attr[0] == b'0')
            {
                return false;
            }
            let id = attr
                .iter()
                .fold(0usize, |v, &c| v * 10 + usize::from(c - b'0'));
            let Some(&value) = palette.get(id) else {
                return false;
            };
            color = value;
        }
        if !unsafe { write(ctx, i, color) } {
            return false;
        }
    }
    true
}

/// Collect first-use styles in the same order as the command-line helper.
///
/// # Safety
/// Read must expose immutable NUL-terminated strings for the whole call.
/// Write must copy each row into independent staging storage.
#[no_mangle]
pub unsafe extern "C" fn ble_color_transitions(
    ctx: *mut std::ffi::c_void,
    len: i64,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    if !(256..=4_194_304).contains(&len) {
        return false;
    }
    let tables = PaintTables { ctx, read, write };
    let mut previous = &b"0"[..];
    let mut changes = Vec::new();
    for i in 0..len {
        let Some(color) = tables.color(i, previous) else {
            return false;
        };
        if color != previous {
            if color.len() > 1 && color[0] == b'0' {
                return false;
            }
            let Ok(value) = std::str::from_utf8(color) else {
                return false;
            };
            changes.push((i as usize, value));
            previous = color;
        }
    }
    let mut rows = Vec::new();
    if transition_rows::write_changes(changes, &mut rows).is_err() {
        return false;
    }
    for (i, row) in rows.split_inclusive_mut(|b| *b == b'\n').enumerate() {
        let Some(last) = row.last_mut() else {
            return false;
        };
        *last = 0;
        if !unsafe { write(ctx, i as i64, row.as_ptr().cast()) } {
            return false;
        }
    }
    true
}

/// Paint a validated sequence of (offset, palette index) pairs.
///
/// # Safety
/// Positions and the cells returned by read must remain valid C strings.
/// Write must copy its argument into a separate copy of the plain glyphs.
#[no_mangle]
pub unsafe extern "C" fn ble_paint_styles(
    ctx: *mut std::ffi::c_void,
    len: i64,
    positions: *const c_char,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    let Ok(data) = unsafe { CStr::from_ptr(positions) }.to_str() else {
        return false;
    };
    let tables = PaintTables { ctx, read, write };
    let mut fields = data.split_ascii_whitespace().map(str::parse::<i64>);
    let mut previous = -1;
    let mut buffer = Vec::new();
    while let Some(index) = fields.next() {
        let (Ok(i), Some(Ok(style))) = (index, fields.next()) else {
            return false;
        };
        if i <= previous
            || i >= len
            || style < 0
            || style >= len
            || !tables.paint(i, style, &mut buffer)
        {
            return false;
        }
        previous = i;
    }
    previous >= 0
}

/// Apply cached styles to the plain glyphs in the private staging array.
///
/// # Safety
/// The context must keep the initial style and every string returned by read
/// valid and immutable for this call. Write must copy its argument before
/// returning and keep all inputs intact.
#[no_mangle]
pub unsafe extern "C" fn ble_paint_cached_range(
    ctx: *mut std::ffi::c_void,
    begin: i64,
    end: i64,
    initial: *const c_char,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    let tables = PaintTables { ctx, read, write };
    let mut previous = unsafe { CStr::from_ptr(initial) }.to_bytes();
    let mut painted = Vec::new();
    for i in begin..end {
        let Some(color) = tables.color(i, previous) else {
            return false;
        };
        if color == previous {
            continue;
        }
        if color.len() > 1 && color[0] == b'0' {
            return false;
        }
        let style = color
            .iter()
            .fold(0i64, |v, &c| v * 10 + i64::from(c - b'0'));
        if !tables.paint(i, style, &mut painted) {
            return false;
        }
        previous = color;
    }
    true
}

/// Restore the exact cached SGR to cells replaced by geometric glyphs.
///
/// # Safety
/// Read must return immutable NUL-terminated cells, or null. Write must
/// copy the supplied bytes into separate staging storage before returning.
#[no_mangle]
pub unsafe extern "C" fn ble_paint_changed_glyphs(
    ctx: *mut std::ffi::c_void,
    count: i64,
    length: i64,
    read: ReadCell,
    write: WriteCell,
) -> bool {
    let tables = PaintTables { ctx, read, write };
    let decimal = |bytes: &[u8]| {
        if bytes.is_empty()
            || (bytes.len() > 1 && bytes[0] == b'0')
            || !bytes.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        std::str::from_utf8(bytes).ok()?.parse::<i64>().ok()
    };
    let mut painted = Vec::new();
    for entry in 0..count {
        let Some(index) = tables.cell(6, entry).and_then(decimal) else {
            return false;
        };
        if index >= length {
            return false;
        }
        let mut style = 0;
        for table in (0..3).rev() {
            let Some(bytes) = tables.cell(table, index) else {
                return false;
            };
            if !bytes.is_empty() {
                let Some(value) = decimal(bytes) else {
                    return false;
                };
                style = value;
                break;
            }
        }
        if !tables.paint(index, style, &mut painted) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_operands_preserve_rhs_boundaries_and_leave_active_names_alone() {
        let rows = ["= 0 $a 18", "= 0 $b 3 21", "= 2 $a 8", "= 4 $a 15",
                    "= 4 $b 4", "= 2 ! 12", "= 3 ! 6", "= 4 $live 23", "cmd O -v 42"];
        assert_eq!(merge_operands(&rows, |name, _| name != "live").unwrap(),
            ["= 0 * 3 18 21", "= 1 ! 6 12", "= 2 $- 8", "= 4 $- 4 15", "= 4 $live 23", "cmd O -v 42"]);
        assert!(merge_operands(&["= 2 ! 1", "= 4 ! bad"], |_, _| true).is_none());
        assert!(merge_operands(&["= 2 $a 1", "= 2 $b 4"], |_, _| false).is_none());
    }

    #[test]
    fn simple_prefix_preserves_character_offsets_and_rejects_short_joins() {
        let args = ["1", "-1", "-1", "1", "3", "2", "5", "4", "6", "7", "8", "9", "$", "$", " if "];
        let input = format!("cmd '{}\n'\n# tail", "界".repeat(256));
        let (header, [_, tree, attr]) = simple::parse(&input, &args).unwrap();
        assert_eq!(header, "syntax-v1 270 1 263 265 3 263\0");
        assert_eq!(tree.split(|&b| b == 0).nth(262).unwrap(), b"4 259 -1 260 - ");
        assert_eq!(attr.split(|&b| b == 0).nth(262).unwrap(), b"7");
        for bad in ["if", "x=y", "$cmd", "cmd; echo"] {
            assert!(simple::parse(&input.replacen("cmd", bad, 1), &args).is_none());
        }
        assert!(simple::parse(&input.replace("'\n#", "'suffix\n#"), &args).is_none());
        assert!(simple::parse(&input.replace("# tail", "echo other"), &args).is_none());
    }

    #[test]
    fn full_paste_preserves_captures_and_trailing_controls() {
        let mut packet = b"paste-raw-v2 10 30 27 91 50 48 49 126 \n\n\x1e\x1e".to_vec();
        let (header, raw, text) = paste_fields(&mut packet).unwrap();
        assert_eq!(header, b"paste-raw-v2 10 30 27 91 50 48 49 126 \0");
        assert_eq!(raw, b"10 30 27 91 50 48 49 126 \0");
        assert_eq!(text, b"\n\x1e\0");
        for bad in [
            "paste-raw-v2 1 part 32 32\n32 \n\x1e", "paste-raw-v2 1 rest 2 \na\x1e",
            "paste-raw-v2 1 \nmissing", "paste-raw-v2 \n\x1e", "paste-raw-v2 1 ", "\n",
        ] {
            let mut copy = bad.as_bytes().to_vec();
            assert!(paste_fields(&mut copy).is_none());
            assert_eq!(copy, bad.as_bytes());
        }
    }

    #[test]
    fn template_queries_are_bounded_by_the_current_frame() {
        assert_eq!(template_query(b"8 3 _A2", 8, 11), Some((8, 3, &b"_A2"[..])));
        assert_eq!(template_query(b"10 0 ?", 8, 11), Some((10, 0, &b"?"[..])));
        for bad in [
            "7 1 a", "11 2 x", "9 3 _A2", "08 0 x", "+8 0 x", "8 4 x", "8 0 ",
            "8 1 12", "8 0 x y", "8 0 x[1]", "8 0 x\n", "8 1 x;", "8 0 é",
        ] {
            assert!(template_query(bad.as_bytes(), 8, 11).is_none(), "{bad}");
        }
    }

    #[test]
    fn declarations_preserve_order_and_reject_non_identifiers() {
        assert_eq!(
            declarations(&[b"x2", b"_name", b"x2"]).unwrap(),
            b"declare IFS=' \t\n'\ndeclare x2; builtin unset -v x2\ndeclare _name; builtin unset -v _name\0"
        );
        for bad in ["", "2", "x[1]", "a;b", "x\ny", "x y", "A", "_", "__ble_word", "_ble_local_x"] {
            assert!(declarations(&[b"x", bad.as_bytes()]).is_none());
        }
    }

    #[test]
    fn scalar_faces_preserve_precedence_and_request_bash_lookahead() {
        let face = |mode, value: Option<&str>, attrs: &str| {
            let p = ble_scalar_face(
                mode,
                value.is_some(),
                value.is_some_and(|s| !s.is_empty()),
                attrs.contains('x'),
                attrs.contains('r'),
                attrs.contains('i'),
                true,
            );
            // SAFETY: non-null results point to static NUL-terminated names.
            (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_str().unwrap())
        };
        assert_eq!(face(3, Some("text"), ""), Some("_ble_attr_VAR"));
        assert_eq!(face(3, Some(""), ""), None);
        assert_eq!(face(3, None, ""), None);
        assert_eq!(face(2, Some("1+2"), "xri"), None);
        assert_eq!(face(0, Some("3"), "xri"), Some("_ble_attr_VAR_EXPORT"));
        assert_eq!(face(0, Some("3"), "ri"), Some("_ble_attr_VAR_READONLY"));
        assert_eq!(face(0, Some("3"), "i"), Some("_ble_attr_VAR_NUMBER"));
        assert_eq!(face(1, None, ""), Some("_ble_attr_VAR_NEW"));
        assert_eq!(face(0, None, ""), Some("_ble_attr_ERR"));
    }

    #[test]
    fn simple_operands_keep_empty_arguments_distinct_from_missing_fields() {
        assert_eq!(operand(b"''"), Some(Operand::Literal(b"")));
        assert_eq!(operand(b"'a $name *'"), Some(Operand::Literal(b"a $name *")));
        assert_eq!(operand(b"-v"), Some(Operand::Literal(b"-v")));
        assert_eq!(operand(br#""$name""#), Some(Operand::Quoted(b"name")));
        assert_eq!(operand(b"$name"), Some(Operand::Bare(b"name")));
        assert_eq!(operand(br#""$ARG""#), Some(Operand::QuotedUpper(b"ARG")));
        assert_eq!(operand(br#""$1""#), Some(Operand::QuotedPositional(b"1")));
        assert_eq!(operand(br#""$@""#), Some(Operand::QuotedPositional(b"@")));
        for word in [&br#""$0""#[..], br#""$10""#, br#""$*""#, br#""$A-B""#, br#""$ARG$x""#] {
            assert_eq!(operand(word), None);
        }
        for word in ["", "$_", "$?", "$1", "$PATH", "$a*", "$a$b", "'a''b'", "${x}", "a=b"] {
            assert_eq!(operand(word.as_bytes()), None, "{word}");
        }
    }

    #[test]
    fn completion_preserves_character_counts_and_rejects_partial_records() {
        fn encode(name: &[u8], word: &[u8], prefix: &[u8], row: &mut [u8]) -> bool {
            let [a, b, c] = [name, word, prefix].map(|s| CStr::from_bytes_with_nul(s).unwrap());
            // SAFETY: the strings are terminated and the output is disjoint.
            unsafe {
                ble_pack_file(
                    a.as_ptr(),
                    b.as_ptr(),
                    c.as_ptr(),
                    row.as_mut_ptr(),
                    row.len(),
                )
            }
        }
        let mut row = [0xff; 64];
        let name = "路/a b\0".as_bytes();
        let word = "路/a\\ b\0".as_bytes();
        let prefix = "路/\0".as_bytes();
        let expected = "file:5,6,2:路/a b路/a\\ b\0".as_bytes();
        assert!(encode(name, word, prefix, &mut row));
        assert_eq!(&row[..expected.len()], expected);
        assert!(!encode(name, word, prefix, &mut row[..expected.len() - 1]));
        assert!(!encode(b"\xff\0", word, prefix, &mut row));
        assert!(encode(b"\0", b"\0", prefix, &mut row));
        assert!(row.starts_with(b"file:0,0,0:\0"));
    }

    #[test]
    fn single_quoted_subject_retains_the_whole_final_character_or_escape() {
        let prefix = "x".repeat(16384);
        for (open, atom, close) in [("'", "界", "'"), ("\"", "\\😀", "\""), ("$'", "\\n", "'")] {
            let word = format!("{open}{prefix}{atom}{close}");
            assert_eq!(
                quoted_subject(word.as_bytes()),
                Some(QuotedSubject::Single {
                    opening: open.len(),
                    last_atom: open.len() + prefix.len(),
                })
            );
        }
        let mut invalid = format!("'{prefix}'").into_bytes();
        invalid[1] = 0xff;
        assert_eq!(quoted_subject(&invalid), None);
        assert_eq!(quoted_subject(b"''"), None);
    }

    #[test]
    fn quoted_matches_retain_prior_nonempty_captures_and_reject_expansions() {
        let prefix = format!("\"{}\"", "x".repeat(16384));
        let ending = r#"$'\x21'"last"$''""''"#;
        let word = format!("{prefix}{ending}");
        assert_eq!(
            quoted_subject(word.as_bytes()),
            Some(QuotedSubject::Suffix(prefix.len()))
        );
        for ending in [r#""$var""#, r#""!event""#, "'open", "bare", "'\u{7f}'"] {
            let word = format!("{prefix}{ending}");
            assert_eq!(quoted_subject(word.as_bytes()), None);
        }
        assert!(!standard_word_regex(b"^(.+)$"));
    }

    #[test]
    fn tails_borrow_the_original_string_and_preserve_trailing_newlines() {
        let text = CStr::from_bytes_with_nul("a界😀\n\n\0".as_bytes()).unwrap();
        for (offset, byte) in [(0, 0), (1, 1), (2, 4), (3, 8), (5, 10), (usize::MAX, 10)] {
            // SAFETY: The original C string stays alive throughout the call.
            let actual = unsafe { ble_utf8_tail(text.as_ptr(), offset) };
            assert_eq!(actual, text.as_ptr().wrapping_add(byte));
        }
        let invalid = CStr::from_bytes_with_nul(b"a\xff\0").unwrap();
        // SAFETY: The C string is terminated, though its contents are not UTF-8.
        assert!(unsafe { ble_utf8_tail(invalid.as_ptr(), 0) }.is_null());
    }

    #[test]
    fn byte_offsets_clip_and_preserve_multibyte_boundaries() {
        let text = "a界😀e\u{301}".repeat(512);
        for (offset, (expected, _)) in text.char_indices().enumerate() {
            assert_eq!(byte_offset(&text, offset), expected);
        }
        for offset in [text.chars().count(), text.len(), usize::MAX] {
            assert_eq!(byte_offset(&text, offset), text.len());
        }
    }

    #[test]
    fn word_slices_use_character_offsets_and_clip_at_the_end() {
        let text = CStr::from_bytes_with_nul("a界😀\n\n\0".as_bytes()).unwrap();
        for (start, length, expected) in [
            (1, 2, "界😀"),
            (0, 0, ""),
            (3, usize::MAX, "\n\n"),
            (usize::MAX, 1, ""),
        ] {
            let mut n = 0;
            // SAFETY: text and the independent output length live throughout this call.
            let ptr = unsafe { ble_utf8_word(text.as_ptr(), start, length, &mut n) };
            assert!(!ptr.is_null());
            // SAFETY: The returned range borrows the still-live input.
            let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), n) };
            assert_eq!(bytes, expected.as_bytes());
        }
        let invalid = CStr::from_bytes_with_nul(b"hi\xff\0").unwrap();
        let mut n = 7;
        // SAFETY: Invalid UTF-8 does not affect the C string's termination.
        assert!(unsafe { ble_utf8_word(invalid.as_ptr(), 0, 2, &mut n) }.is_null());
        assert_eq!(n, 7);
    }
}
