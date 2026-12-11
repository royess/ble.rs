use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "expected a complete paste frame")
}

// Input starts immediately after the paste widget has consumed CSI 200~.
// Keep the end marker for the existing widget, which dispatches to the active
// keymap with the normalized code points (including NULs for Vi repeat).
fn normalize(input: &str) -> io::Result<Vec<u32>> {
    let mut output = Vec::new();
    let mut previous_cr = false;
    // Bash joins the raw arguments with one space and appends a newline
    // via a here-string. An empty argument has its own decoder semantics.
    let mut codes = input.strip_suffix('\n').unwrap_or(input).split(' ').peekable();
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
        if c == 126 && (output.ends_with(&[27, 91, 50, 48, 49, 126])
            || output.ends_with(&[155, 50, 48, 49, 126]))
        {
            return if codes.peek().is_none() { Ok(output) } else { Err(invalid()) };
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

#[cfg(test)]
mod tests {
    use super::*;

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
