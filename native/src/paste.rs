use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "expected a complete paste frame",
    )
}

// Non-canonical numbers may be octal, hex or Bash arithmetic expressions.
fn decimal(word: &str) -> io::Result<u32> {
    if !word.bytes().all(|b| b.is_ascii_digit()) || (word.len() > 1 && word.starts_with('0')) {
        return Err(invalid());
    }
    word.parse().map_err(|_| invalid())
}

// Input starts immediately after the paste widget has consumed CSI 200~.
// Keep the end marker for the existing widget, which dispatches to the active
// keymap with the normalized code points (including NULs for Vi repeat).
fn normalize(input: &str) -> io::Result<Vec<u32>> {
    let mut output = Vec::new();
    let mut previous_cr = false;
    // Bash joins the raw arguments with one space and appends a newline
    // via a here-string. An empty argument has its own decoder semantics.
    let mut codes = input
        .strip_suffix('\n')
        .unwrap_or(input)
        .split(' ')
        .peekable();
    while let Some(word) = codes.next() {
        let c = decimal(word)?;
        // Macro/error flags and ble.sh's synthetic keys need decoder handling.
        if c > 0x10ffff || matches!(c, 0x07b9 | 0x07ba | 0x07bc) {
            return Err(invalid());
        }
        if c != 10 || !previous_cr {
            output.push(if c == 13 { 10 } else { c });
        }
        previous_cr = c == 13;
        if c == 126
            && (output.ends_with(&[27, 91, 50, 48, 49, 126])
                || output.ends_with(&[155, 50, 48, 49, 126]))
        {
            return if codes.peek().is_none() {
                Ok(output)
            } else {
                Err(invalid())
            };
        }
    }
    Err(invalid())
}

pub fn insert_text() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().lock().read_to_string(&mut input)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for key in input.strip_suffix('\0').ok_or_else(invalid)?.split('\0') {
        let c = char::from_u32(decimal(key)?).ok_or_else(invalid)?;
        if c != '\0' {
            let mut buf = [0; 4];
            out.write_all(c.encode_utf8(&mut buf).as_bytes())?;
        }
    }
    // Bash command substitution would strip trailing newlines.
    out.write_all(b"\x1e")?;
    out.flush()
}

pub fn run() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().lock().read_to_string(&mut input)?;
    let codes = normalize(&input)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for c in codes {
        write!(out, "{c} ")?;
    }
    out.flush()
}

// The replay record is deliberately decimal for the ordinary Bash decoder.
// Emit the same digits without invoking the formatter for each input byte.
fn append_bytes(raw: &mut Vec<u8>, bytes: &[u8]) {
    raw.reserve(bytes.len() * 4);
    for &b in bytes {
        if b >= 100 {
            raw.push(b'0' + b / 100);
        }
        if b >= 10 {
            raw.push(b'0' + b / 10 % 10);
        }
        raw.push(b'0' + b % 10);
        raw.push(b' ');
    }
}

pub fn read_terminal(with_codes: bool) -> io::Result<()> {
    read_terminal_into(with_codes, &mut io::stdout().lock())
}

// Read through a separate file description so a nonblocking read neither changes
// Readline's terminal flags nor races a Bash readiness check. Architectures
// with other O_NONBLOCK values continue through the shell reader.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "riscv64"
    )
))]
pub fn read_terminal_into(with_codes: bool, out: &mut impl Write) -> io::Result<()> {
    use std::fs::OpenOptions;
    use std::io::IsTerminal;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    if !io::stdin().is_terminal() {
        return Err(invalid());
    }
    const O_NONBLOCK: i32 = 0o4000;
    let mut terminal = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open("/proc/self/fd/0")?;
    // Stream a replayable record first. Bash keeps this in memory even when
    // validation fails, a later read fails, or the filesystem is full.
    out.write_all(b"paste-raw-v2 ")?;
    let mut raw = Vec::new();
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 16384];
    let idle = Duration::from_millis(20);
    let mut deadline = Instant::now() + idle;
    loop {
        match terminal.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                // Keep every consumed byte for ordinary keymap/decoder fallback.
                raw.clear();
                append_bytes(&mut raw, &buffer[..n]);
                out.write_all(&raw)?;
                out.flush()?;
                let start = bytes.len().saturating_sub(5);
                bytes.extend_from_slice(&buffer[..n]);
                if bytes[start..]
                    .windows(6)
                    .any(|s| s == b"\x1b[201~" || s == b"\xc2\x9b201~")
                {
                    break;
                }
                deadline = Instant::now() + idle;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(e),
        }
    }
    write_paste(&bytes, with_codes, out)
}

#[cfg(not(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "riscv64"
    )
)))]
pub fn read_terminal_into(_: bool, _: &mut impl Write) -> io::Result<()> {
    Err(invalid())
}

fn write_paste(bytes: &[u8], with_codes: bool, out: &mut impl Write) -> io::Result<()> {
    let end = bytes
        .windows(6)
        .position(|s| s == b"\x1b[201~" || s == b"\xc2\x9b201~");
    let (body, following) = match end {
        Some(end) => (&bytes[..end], &bytes[end + 6..]),
        None if bytes.len() >= 256 => (bytes, &[][..]),
        None => return Err(invalid()),
    };
    let body = std::str::from_utf8(body).map_err(|_| invalid())?;
    let with_codes = with_codes || end.is_none();

    let mut text = String::with_capacity(body.len());
    let mut codes = Vec::new();
    let mut previous_cr = false;
    for c in body.chars() {
        if matches!(c, '\u{7b9}' | '\u{7ba}' | '\u{7bc}') {
            return Err(invalid());
        }
        if c != '\n' || !previous_cr {
            let normalized = if c == '\r' { '\n' } else { c };
            // Bash strings omit NUL, but Vi repeat records its key code.
            if end.is_some() && normalized != '\0' {
                text.push(normalized);
            }
            if with_codes {
                write!(codes, "{} ", u32::from(normalized))?;
            }
        }
        previous_cr = c == '\r';
    }
    // An older shell reader sees this extension after the raw backup and
    // replays all bytes. An updated reader only replays the following keys.
    if end.is_none() {
        // A later read resumes the same widget, including CRLF folding and
        // any incomplete terminator. The last byte is for Bash's abort check.
        write!(
            out,
            "part {} {}",
            u32::from(body.chars().next_back().unwrap()),
            bytes[bytes.len() - 1]
        )?;
    } else if !following.is_empty() {
        out.write_all(b"rest ")?;
        for byte in following {
            write!(out, "{byte} ")?;
        }
    }
    out.write_all(b"\n")?;
    if with_codes {
        out.write_all(&codes)?;
        out.write_all(b"\n")?;
    }
    if end.is_some() {
        out.write_all(text.as_bytes())?;
    }
    // Keep trailing newlines intact through Bash command substitution.
    out.write_all(b"\x1e")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_matches_decimal_format_across_reads() {
        let mut raw = Vec::new();
        let bytes: Vec<_> = (0..=255).collect();
        for chunk in bytes.chunks(13) {
            append_bytes(&mut raw, chunk);
        }
        let expected: String = bytes.iter().map(|b| format!("{b} ")).collect();
        assert_eq!(raw, expected.as_bytes());
    }

    #[test]
    fn terminal_frame_retains_newlines_and_vi_key_codes() {
        let mut out = Vec::new();
        write_paste("中\0\r\n\r\x1b[201~".as_bytes(), true, &mut out).unwrap();
        assert_eq!(out, "\n20013 0 10 10 \n中\n\n\x1e".as_bytes());
        out.clear();
        write_paste("a\u{9b}201~".as_bytes(), false, &mut out).unwrap();
        assert_eq!(out, b"\na\x1e");
    }

    #[test]
    fn incomplete_or_unsupported_terminal_frames_need_replay() {
        for input in [
            &b"a\x1b[20"[..],
            b"\xff\x1b[201~",
            "\u{7bc}\x1b[201~".as_bytes(),
        ] {
            let mut out = Vec::new();
            assert!(write_paste(input, true, &mut out).is_err());
            assert!(out.is_empty());
        }
    }

    #[test]
    fn following_keys_are_replayed_verbatim_after_the_first_frame() {
        let mut out = Vec::new();
        write_paste(b"a\xc2\x9b201~\x00\xff\x1b[201~", true, &mut out).unwrap();
        assert_eq!(out, b"rest 0 255 27 91 50 48 49 126 \n97 \na\x1e");
    }

    #[test]
    fn a_paced_chunk_preserves_codepoints_and_the_last_raw_cr() {
        let body = "文".repeat(120) + "\0\r\n\r";
        let mut out = Vec::new();
        write_paste(body.as_bytes(), false, &mut out).unwrap();
        let expected = format!("part 13 13\n{}0 10 10 \n\x1e", "25991 ".repeat(120));
        assert_eq!(out, expected.as_bytes());

        let mut split = body.into_bytes();
        split.push(0xe4);
        assert!(write_paste(&split, false, &mut Vec::new()).is_err());
    }

    #[test]
    fn folds_crlf_and_preserves_embedded_input() {
        assert_eq!(
            normalize("13 10 13 13 0 20013 126 155 50 48 49 126\n").unwrap(),
            [10, 10, 10, 0, 20013, 126, 155, 50, 48, 49, 126]
        );
    }

    #[test]
    fn incomplete_multiple_and_synthetic_frames_fall_back() {
        for s in [
            "27 91 50 48",
            "155 50 48 49 126 97 126",
            "1980 91 50 48 49 126",
            "1073741825 155 50 48 49 126",
            "010 155 50 48 49 126",
            "65 13  10 66 155 50 48 49 126",
        ] {
            assert!(normalize(s).is_err());
        }
    }
}
