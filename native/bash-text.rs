//! Character-indexed slices for the optional Bash loadable builtin.
use std::ffi::{c_char, CStr};
use std::ptr;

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
    let at = s.char_indices().nth(offset).map_or(s.len(), |(i, _)| i);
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
    let mut chars = s.char_indices();
    let start = chars.nth(offset).map_or(s.len(), |(i, _)| i);
    let end = if length == 0 {
        start
    } else {
        chars.nth(length - 1).map_or(s.len(), |(i, _)| i)
    };
    // SAFETY: The caller supplies a writable size separate from the string.
    unsafe { *size = end - start };
    text.wrapping_add(start)
}

// Match exactly the standard is-simple, is-simple-noglob and slash-component
// expressions built by simple-word/update and get-rex_element. A replacement
// expression can capture an earlier token, even when it accepts the same word.
fn standard_word_regex(pattern: &[u8]) -> bool {
    const QUOTED: &[u8] = br#"^(\\.|'[^']*'|\$'([^'\]|\\.)*'|\$?"([^$"`\!]|\\.|"#;
    const PARAM: &[u8] = br#"\$([-*@#?$!0_]|[1-9][0-9]*|[_a-zA-Z][_a-zA-Z0-9]*)|\$\{(#?[-*@#?$!0]|[#!]?([1-9][0-9]*|[_a-zA-Z][_a-zA-Z0-9]*))\}"#;
    const SPECIAL: &[u8] = b" \t\n;|&()<>$\"`\\'^!]";
    let Some(rest) = pattern
        .strip_prefix(QUOTED)
        .and_then(|p| p.strip_prefix(PARAM))
        .and_then(|p| p.strip_prefix(br#")*"|"#))
    else {
        return false;
    };
    if let Some(end) = rest
        .strip_prefix(b"[^[?*")
        .and_then(|p| p.strip_prefix(SPECIAL))
    {
        return end == b")+$";
    }
    let Some(class) = rest
        .strip_prefix(PARAM)
        .and_then(|p| p.strip_prefix(br"|\[[!^]|[^"))
    else {
        return false;
    };
    if let Some(end) = class.strip_prefix(SPECIAL) {
        return end == b")+$";
    }
    matches!(
        class
            .strip_prefix(b"/")
            .and_then(|p| p.strip_prefix(SPECIAL)),
        Some(b")+/?|^/" | b")+[/]?|^[/]")
    )
}

// In these repeated expressions group one is the last token, and the nested
// groups refer to the last participating alternatives. Plain single quotes
// have no nested group. No parameter alternative participates in a literal.
fn quoted_match_suffix(word: &[u8]) -> Option<usize> {
    if word.len() < 16384 {
        return None;
    }
    let mut pos = 0;
    let mut last_double = None;
    let mut last_ansi = None;
    let mut last_piece = 0;
    while pos < word.len() {
        last_piece = pos;
        let (quote, ansi) = match &word[pos..] {
            [b'$', b'\'', ..] => (b'\'', true),
            [q @ (b'\'' | b'"'), ..] => (*q, false),
            _ => return None,
        };
        pos += if ansi { 2 } else { 1 };
        let start = pos;
        loop {
            let c = *word.get(pos)?;
            pos += 1;
            if c == quote {
                break;
            }
            if !matches!(c, b' '..=b'~' | b'\t' | b'\n' | b'\r')
                || quote == b'"' && matches!(c, b'$' | b'`' | b'!')
            {
                return None;
            }
            if c == b'\\' && (ansi || quote == b'"') {
                if !matches!(word.get(pos)?, b' '..=b'~' | b'\t' | b'\n' | b'\r') {
                    return None;
                }
                pos += 1;
            }
        }
        if pos - start > 1 {
            if ansi {
                last_ansi = Some(last_piece);
            } else if quote == b'"' {
                last_double = Some(last_piece);
            }
        }
    }
    let start = last_piece
        .min(last_double.unwrap_or(last_piece))
        .min(last_ansi.unwrap_or(last_piece));
    (start > word.len() / 2).then_some(start)
}

/// Return a shorter subject for a supported POSIX ERE, or a null pointer.
///
/// # Safety
/// Both inputs must remain valid C strings through the match.
#[no_mangle]
pub unsafe extern "C" fn ble_quoted_match_suffix(
    word: *const c_char,
    pattern: *const c_char,
) -> *const c_char {
    // SAFETY: The adapter inspects passive shell bindings and retains the input.
    let pattern = unsafe { CStr::from_ptr(pattern) }.to_bytes();
    if !standard_word_regex(pattern) {
        return ptr::null();
    }
    let bytes = unsafe { CStr::from_ptr(word) }.to_bytes();
    quoted_match_suffix(bytes).map_or(ptr::null(), |start| word.wrapping_add(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_matches_retain_prior_nonempty_captures_and_reject_expansions() {
        let prefix = format!("\"{}\"", "x".repeat(16384));
        let ending = r#"$'\x21'"last"$''""''"#;
        let word = format!("{prefix}{ending}");
        assert_eq!(quoted_match_suffix(word.as_bytes()), Some(prefix.len()));
        for ending in [r#""$var""#, r#""!event""#, "'open", "bare", "'界'"] {
            let word = format!("{prefix}{ending}");
            assert_eq!(quoted_match_suffix(word.as_bytes()), None);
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
