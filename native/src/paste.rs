use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "expected a complete paste frame",
    )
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
        // Bash's arithmetic also accepts octal, hex and expressions. Leave
        // those to Bash if a caller supplies them to ble-decode-char.
        if !word.bytes().all(|b| b.is_ascii_digit()) || (word.len() > 1 && word.starts_with('0')) {
            return Err(invalid());
        }
        let c = word.parse::<u32>().map_err(|_| invalid())?;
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
pub fn read_terminal(with_codes: bool) -> io::Result<()> {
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
    let mut out = io::stdout().lock();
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
                for byte in &buffer[..n] {
                    write!(raw, "{byte} ")?;
                }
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
    write_paste(&bytes, with_codes, &mut out)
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
pub fn read_terminal(_: bool) -> io::Result<()> {
    Err(invalid())
}

fn write_paste(bytes: &[u8], with_codes: bool, out: &mut impl Write) -> io::Result<()> {
    let frame = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let body = frame
        .strip_suffix("\x1b[201~")
        .or_else(|| frame.strip_suffix("\u{9b}201~"))
        .ok_or_else(invalid)?;
    if body.contains("\x1b[201~") || body.contains("\u{9b}201~") {
        return Err(invalid());
    }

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
            if normalized != '\0' {
                text.push(normalized);
            }
            if with_codes {
                write!(codes, "{} ", u32::from(normalized))?;
            }
        }
        previous_cr = c == '\r';
    }
    out.write_all(b"\n")?;
    if with_codes {
        out.write_all(&codes)?;
        out.write_all(b"\n")?;
    }
    out.write_all(text.as_bytes())?;
    // Keep trailing newlines intact through Bash command substitution.
    out.write_all(b"\x1e")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn terminal_frames_with_split_or_trailing_input_need_replay() {
        for input in [
            &b"a\x1b[20"[..],
            b"a\x1b[201~b",
            b"\xff\x1b[201~",
            b"a\x1b[201~b\xc2\x9b201~",
            "\u{7bc}\x1b[201~".as_bytes(),
        ] {
            let mut out = Vec::new();
            assert!(write_paste(input, true, &mut out).is_err());
            assert!(out.is_empty());
        }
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
