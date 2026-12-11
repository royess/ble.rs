use std::ffi::OsString;
use std::io::{self, BufWriter, Read, Write};

const FIELD_SEPARATOR: u8 = 0x1c;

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
    let data = fields
        .next()
        .ok_or_else(|| invalid("missing action data"))?;
    let prefix = fields.next().ok_or_else(|| invalid("missing prefix"))?;
    let records: Vec<_> = fields.collect();
    if records.len() % 2 != 0 {
        return Err(invalid("mismatched candidate and insertion counts"));
    }
    let (candidates, insertions) = records.split_at(records.len() / 2);
    let pairs = candidates.iter().copied().zip(insertions.iter().copied());
    write_packs(action, data, prefix, pairs, utf8, out)
}

fn write_packs<'a>(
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

fn common_prefix(input: &[u8], utf8: bool, out: &mut impl Write) -> io::Result<()> {
    let input = input
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("truncated input"))?;
    write_prefix(input.split(|&b| b == 0), utf8, out)
}

fn write_prefix<'a>(
    mut words: impl Iterator<Item = &'a [u8]>,
    utf8: bool,
    out: &mut impl Write,
) -> io::Result<()> {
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
    out.write_all(&[0])
}

// The count disambiguates joined rows from filenames containing FS. Headers
// are ordinary NUL-delimited fields and may contain FS themselves.
fn joined_rows<const HEADERS: usize, const ROWS: usize>(
    input: &[u8],
) -> io::Result<([&[u8]; HEADERS], [&[u8]; ROWS])> {
    let mut fields = input
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("truncated completion rows"))?
        .split(|&byte| byte == 0);
    let count = fields
        .next()
        .and_then(|s| std::str::from_utf8(s).ok()?.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .ok_or_else(|| invalid("invalid row length"))?;
    let mut headers = [&[][..]; HEADERS];
    let mut rows = [&[][..]; ROWS];
    for header in &mut headers {
        *header = fields.next().ok_or_else(|| invalid("missing header"))?;
    }
    for row in &mut rows {
        *row = fields
            .next()
            .ok_or_else(|| invalid("missing completion row"))?;
        if row.iter().filter(|&&byte| byte == FIELD_SEPARATOR).count() != count - 1 {
            return Err(invalid("ambiguous completion row"));
        }
    }
    if fields.next().is_some() {
        return Err(invalid("unexpected completion row"));
    }
    Ok((headers, rows))
}

fn pack_rows(input: &[u8], utf8: bool, framed: bool, out: &mut impl Write) -> io::Result<()> {
    let ([action, data, prefix], [names, inserts]) = joined_rows(input)?;
    if framed {
        out.write_all(b"packed-v1\0")?;
    }
    let candidates = names.split(|&byte| byte == FIELD_SEPARATOR);
    let insertions = inserts.split(|&byte| byte == FIELD_SEPARATOR);
    write_packs(action, data, prefix, candidates.zip(insertions), utf8, out)?;
    if framed {
        out.write_all(b"end-packed-v1\0")?;
    }
    Ok(())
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
        Some("pack-file-rows") => pack_rows(&input, utf8, true, &mut out),
        Some("pack-rows") => pack_rows(&input, utf8, false, &mut out),
        Some("prefix-rows") => {
            let ([], [row]) = joined_rows(&input)?;
            write_prefix(row.split(|&byte| byte == FIELD_SEPARATOR), utf8, &mut out)
        }
        Some("prefix") => common_prefix(&input, utf8, &mut out),
        _ => Err(invalid("unknown completion operation")),
    }?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_rows_keep_empty_and_multiline_records() {
        let rows = b"3\0file\0tag\x1c\0\0a\nb\x1c\x1cz\0x\x1cy\x1c\0";
        let mut actual = Vec::new();
        pack_rows(rows, true, false, &mut actual).unwrap();
        let mut expected = Vec::new();
        pack(b"file\0tag\x1c\0\0a\nb\0\0z\0x\0y\0\0", true, &mut expected).unwrap();
        assert_eq!(actual, expected);
        for bad in [&b"2\0a\x1cb\x1cc\0"[..], b"2\0a\0", b"1\0z", b"1\0a\0b\0"] {
            assert!(joined_rows::<0, 1>(bad).is_err());
        }
    }

    #[test]
    fn file_batch_finishes_only_after_every_record() {
        let mut out = Vec::new();
        pack_rows(b"2\0file\0\0\0a\x1cb\0x\x1cy\0", true, true, &mut out).unwrap();
        assert_eq!(out, b"packed-v1\0file:1,1,0:ax\0file:1,1,0:by\0end-packed-v1\0");

        out.clear();
        assert!(pack_rows(b"2\0file\0\0\0a\x1c\xff\0x\x1cy\0", true, true, &mut out).is_err());
        assert!(!out.ends_with(b"end-packed-v1\0"));
    }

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
