use crate::layout::{invalid, width_plan, write_frame};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, Read, Write};

// Bash supplies widths from its own character tables and user configuration.
// Bound the setup cost on input that will ultimately need the Bash fallback.
fn alphabet(text: &str, output: &mut impl Write) -> io::Result<()> {
    let mut codes = BTreeSet::new();
    for c in text.chars() {
        if !c.is_ascii() {
            codes.insert(c);
            if codes.len() > 2048 {
                return Err(invalid());
            }
        } else if c.is_ascii_control() && !matches!(c, '\t' | '\n') {
            return Err(invalid());
        }
    }
    for c in codes {
        writeln!(output, "{}", u32::from(c))?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum CompactBreak {
    Base,
    Joiner,
    Mark,
    Unsupported,
}
include!(concat!(env!("OUT_DIR"), "/compact_breaks.rs"));

// Avoid allocating shell tables and loading the adapter for a short paste
// that will require scalar layout. The live Bash rules still decide layout.
fn compact_check(text: &str) -> io::Result<()> {
    let mut base = None;
    for c in text.chars() {
        if c.is_ascii() {
            base = match c {
                '\n' | '\t' => None,
                ' '..='~' => Some(c),
                _ => return Err(invalid()),
            };
        } else {
            let i = COMPACT_BREAKS.partition_point(|&(start, _)| start <= u32::from(c));
            match COMPACT_BREAKS[i - 1].1 {
                CompactBreak::Base => base = Some(c),
                CompactBreak::Mark if base.is_some() => (),
                CompactBreak::Joiner if base.is_some_and(|c| !c.is_ascii()) => (),
                _ => return Err(invalid()),
            }
        }
    }
    Ok(())
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    let args = if args.first().is_some_and(|arg| arg == "--here-string") {
        // Bash appends one LF to the input supplied by a here-string.
        if text.pop() != Some('\n') {
            return Err(invalid());
        }
        &args[1..]
    } else {
        args
    };
    let mut output = io::BufWriter::new(io::stdout().lock());
    if args.len() == 1 && args[0] == "compact-check" {
        return compact_check(&text);
    }
    if args.len() == 1 && args[0] == "alphabet" {
        alphabet(&text, &mut output)?;
        return output.flush();
    }
    if args.first().is_some_and(|arg| arg == "width-plan") {
        width_plan(&text, &args[1..], &mut output)?;
        return output.flush();
    }
    write_frame(&text, args, &mut output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_layout_declines_isolated_marks_before_planning_widths() {
        for text in ["กำลังดำเนินการ\n", "检查结果 ⚠️", "A\u{301}", "👩‍💻", "한글"]
        {
            assert!(compact_check(text).is_ok(), "{text:?}");
        }
        for text in [
            "\u{301}注意",
            "摘要\n\u{301}",
            "\t\u{e33}",
            "a\u{200d}",
            "\u{600}A",
        ] {
            assert!(compact_check(text).is_err(), "{text:?}");
        }
    }
}
