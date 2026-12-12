//! Plain ASCII labels with a balanced subset of SGR. Keep the original
//! drawing boundaries so the shell can render each style with its live palette.
use std::ffi::{c_char, c_void, CStr, CString};

#[derive(Debug, PartialEq)]
enum Part<'a> {
    Text(&'a str),
    Style(u32),
}

fn parse(mut text: &str, cols: usize) -> Option<(usize, Vec<Part<'_>>)> {
    if text.len() > 512 || !text.bytes().all(|c| matches!(c, 27 | 32..=126)) {
        return None;
    }
    let mut width = 0;
    let mut style = 0;
    let mut parts = Vec::new();
    while !text.is_empty() {
        if let Some(rest) = text.strip_prefix("\x1b[") {
            let (params, rest) = rest.split_once('m')?;
            for param in params.split(';') {
                match param.as_bytes() {
                    b"" | b"0" => style = 0,
                    b"1" => style |= 1,
                    [b'3', n @ b'0'..=b'7'] | [b'3', b'8', b':', b'5', b':', n @ b'0'..=b'7'] => {
                        style = (style & 1) | 0x10000 | u32::from(n - b'0') << 8;
                    }
                    _ => return None,
                }
            }
            parts.push(Part::Style(style));
            text = rest;
        } else if let Some(rest) = text.strip_prefix("\x1b(B") {
            parts.push(Part::Text("\x1b(B"));
            text = rest;
        } else {
            let end = text.find('\x1b').unwrap_or(text.len());
            width += end;
            if end == 0 || width >= cols {
                return None;
            }
            parts.push(Part::Text(&text[..end]));
            text = &text[end..];
        }
    }
    (style == 0).then_some((width, parts))
}

/// Stage width in slot zero and one cell per original drawing operation.
/// Nonzero styles use a sparse second table, skipping palette lookup for resets.
///
/// # Safety
/// The caller keeps text alive and copies each string before returning.
/// Both output arrays are private to this call and discarded on failure.
#[no_mangle]
pub unsafe extern "C" fn ble_label(
    text: *const c_char,
    cols: usize,
    ctx: *mut c_void,
    put: unsafe extern "C" fn(*mut c_void, usize, *const c_char, u32) -> bool,
) -> bool {
    let Ok(text) = unsafe { CStr::from_ptr(text) }.to_str() else { return false };
    let Some((width, parts)) = parse(text, cols) else { return false };
    let width = width.to_string();
    for (index, part) in std::iter::once(Part::Text(&width)).chain(parts).enumerate() {
        let (data, style) = match part {
            Part::Text(s) => (Some(s), 0),
            Part::Style(g) => (None, g),
        };
        let Ok(value) = data.map(CString::new).transpose() else { return false };
        let ptr = value.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
        // SAFETY: The adapter copies this cell synchronously.
        if !unsafe { put(ctx, index, ptr, style) } {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_preserve_resets_and_width() {
        let text = "\x1b[1;35mhi\x1b(B\x1b[m!";
        let (width, parts) = parse(text, 4).unwrap();
        assert_eq!(width, 3);
        assert_eq!(parts, [Part::Style(0x10501), Part::Text("hi"), Part::Text("\x1b(B"),
                           Part::Style(0), Part::Text("!")]);
        assert_eq!(parse("\x1b[0;38:5:5mA\x1b[0m", 2), parse("\x1b[35mA\x1b[m", 2));
        assert!(parse(text, 3).is_none());
        for text in ["a\tb", "中文", "\x1b[7m", "\x1b[1ma", "\x1b[2J", "\x1b[38:5:8m\x1b[m"] {
            assert!(parse(text, 80).is_none());
        }
    }
}
