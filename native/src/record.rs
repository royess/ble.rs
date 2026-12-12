use std::io::{self, Write};

pub(super) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// The caller selects UTF-8 only when Bash counts Unicode scalar values.
// For other locales non-ASCII data goes through the original Bash loop.
pub(super) fn char_count(value: &[u8], utf8: bool) -> io::Result<usize> {
    if value.is_ascii() {
        return Ok(value.len());
    }
    if utf8 {
        if let Ok(text) = std::str::from_utf8(value) {
            return Ok(text.chars().count());
        }
    }
    Err(invalid("unsupported completion encoding"))
}

pub(super) fn write_packs<'a>(
    action: &[u8],
    data: &[u8],
    prefix: &[u8],
    pairs: impl Iterator<Item = (&'a [u8], &'a [u8])>,
    utf8: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let prefix_len = char_count(prefix, utf8)?;
    for (name, word) in pairs {
        let name_len = char_count(name, utf8)?;
        let word_len = char_count(word, utf8)?;
        let matched = if name.starts_with(prefix) {
            prefix_len
        } else {
            0
        };
        out.write_all(action)?;
        write!(out, ":{name_len},{word_len},{matched}:")?;
        out.write_all(name)?;
        out.write_all(word)?;
        out.write_all(data)?;
        out.write_all(&[0])?;
    }
    Ok(())
}
