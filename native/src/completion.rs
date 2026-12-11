use std::ffi::OsString;
use std::io::{self, BufWriter, Read, Write};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// The caller selects UTF-8 only when Bash counts Unicode scalar values.
// For other locales non-ASCII data goes through the original Bash loop.
fn char_count(value: &[u8], utf8: bool) -> io::Result<usize> {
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

// The header (action, action data, prefix) is followed by two equal-sized
// lists: the candidates and their already-quoted insertions. Each field,
// including an empty field, ends in NUL.
fn pack(input: &[u8], utf8: bool, out: &mut impl Write) -> io::Result<()> {
    let input = input
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("truncated input"))?;
    let mut fields = input.split(|&b| b == 0);
    let action = fields.next().ok_or_else(|| invalid("missing action"))?;
    let data = fields.next().ok_or_else(|| invalid("missing action data"))?;
    let prefix = fields.next().ok_or_else(|| invalid("missing prefix"))?;
    let prefix_len = char_count(prefix, utf8)?;
    let records: Vec<_> = fields.collect();
    if records.len() % 2 != 0 {
        return Err(invalid("mismatched candidate and insertion counts"));
    }
    let (candidates, insertions) = records.split_at(records.len() / 2);
    for (&name, &word) in candidates.iter().zip(insertions) {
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
    out.flush()
}

fn common_prefix(input: &[u8], utf8: bool, out: &mut impl Write) -> io::Result<()> {
    let input = input
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("truncated input"))?;
    let mut words = input.split(|&b| b == 0);
    let first = words.next().ok_or_else(|| invalid("missing words"))?;
    char_count(first, utf8)?;
    let mut common = first;
    for word in words {
        char_count(word, utf8)?;
        let matched = common.iter().zip(word).take_while(|(a, b)| a == b).count();
        common = &common[..matched];
    }
    // The last matching byte can be in the middle of a multibyte character.
    if utf8 {
        if let Err(error) = std::str::from_utf8(common) {
            common = &common[..error.valid_up_to()];
        }
    }
    out.write_all(common)?;
    out.write_all(&[0])?;
    out.flush()
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let [operation, mode] = args else {
        return Err(invalid("expected operation and encoding"));
    };
    let utf8 = match mode.to_str() {
        Some("ascii") => false,
        Some("utf8") => true,
        _ => return Err(invalid("expected completion encoding")),
    };
    let mut input = Vec::new();
    io::stdin().lock().read_to_end(&mut input)?;
    let mut out = BufWriter::new(io::stdout().lock());
    match operation.to_str() {
        Some("pack") => pack(&input, utf8, &mut out),
        Some("prefix") => common_prefix(&input, utf8, &mut out),
        _ => Err(invalid("unknown completion operation")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_keeps_real_character_lengths_and_empty_records() {
        let mut out = Vec::new();
        let input = "file\0tag\0路/\0路/a\nb\0\0路/a$'\\n'b\0\0";
        pack(input.as_bytes(), true, &mut out).unwrap();
        let expected = "file:5,9,2:路/a\nb路/a$'\\n'btag\0file:0,0,0:tag\0";
        assert_eq!(out, expected.as_bytes());
    }

    #[test]
    fn declines_bytes_outside_the_selected_encoding() {
        assert!(pack(b"file\0\0\0x\xff\0x\xff\0", true, &mut Vec::new()).is_err());
        assert!(pack("file\0\0\0界\0界\0".as_bytes(), false, &mut Vec::new()).is_err());
    }

    #[test]
    fn prefix_ends_on_a_character_boundary_and_keeps_newlines() {
        let mut out = Vec::new();
        common_prefix("路径\n甲\0路径\n申\0".as_bytes(), true, &mut out).unwrap();
        assert_eq!(out, "路径\n\0".as_bytes());
    }
}
