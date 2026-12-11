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

#[cfg(test)]
mod tests {
    use super::*;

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
}
