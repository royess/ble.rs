use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "unsupported text layout")
}

fn number(arg: &OsStr) -> io::Result<usize> {
    arg.to_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)
}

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

#[derive(Clone, Copy)]
enum Hangul {
    L,
    V,
    T,
    Lv,
    Lvt,
}

impl Hangul {
    // Grapheme boundary rules GB6–GB8 consult the immediately preceding
    // class, including when part of the syllable is already precomposed.
    fn joins(self, next: Self) -> bool {
        use Hangul::*;
        matches!(
            (self, next),
            (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T)
        )
    }
}

#[derive(Clone, Copy)]
enum Metric {
    Base(usize),
    Pictograph(usize),
    Regional(usize),
    Hangul(Hangul, usize),
    Consonant(usize),
    Extend,
    IndicExtend,
    Linker,
    Joiner,
    Variation(Option<usize>),
}

// The Bash textmap treats an ASCII base separately from its combining marks.
// Other bases carry the complete grapheme in their first display cell. The
// plain highlighting layer always keeps one glyph per input character.
fn grapheme<'a>(
    text: &'a str,
    base: char,
    metrics: &HashMap<char, Metric>,
    join_emoji: bool,
) -> io::Result<(usize, &'a str)> {
    let metric = if base.is_ascii_graphic() || base == ' ' {
        Metric::Base(1)
    } else {
        *metrics.get(&base).ok_or_else(invalid)?
    };
    let base_width = match metric {
        Metric::Base(w)
        | Metric::Pictograph(w)
        | Metric::Regional(w)
        | Metric::Hangul(_, w)
        | Metric::Consonant(w) => w,
        _ => return Err(invalid()), // a leading mark may need a dotted-circle glyph
    };
    let mut width = base_width;
    let mut bytes = base.len_utf8();
    // GB12/13 pair immediate regional indicators from the start of a run.
    let mut adjacent_regional = matches!(metric, Metric::Regional(_));
    let mut after_joiner = false;
    // GB9c needs a preceding consonant and at least one linker. The
    // shell only marks consonants when the active Unicode rules allow GB9c.
    let mut consonant = matches!(metric, Metric::Consonant(_));
    let mut linked = false;
    let mut previous = metric;
    if !metrics.is_empty() {
        for next in text[bytes..].chars() {
            let Some(current) = metrics.get(&next).copied() else {
                break;
            };
            match current {
                Metric::Regional(_) if adjacent_regional => (),
                Metric::Hangul(next, _) if matches!(previous, Metric::Hangul(prev, _) if prev.joins(next)) => {
                    ()
                }
                Metric::Variation(presentation) => {
                    // The ASCII fast path only extends the glyph; its width stays one.
                    if !base.is_ascii() {
                        width = presentation.unwrap_or(base_width);
                    }
                    after_joiner = false;
                }
                Metric::Extend => {
                    consonant = false;
                    linked = false;
                    after_joiner = false;
                }
                Metric::IndicExtend => after_joiner = false,
                Metric::Linker => {
                    linked = consonant;
                    after_joiner = false;
                }
                Metric::Consonant(_) if linked => {
                    linked = false;
                    after_joiner = false;
                }
                Metric::Joiner if !base.is_ascii() => after_joiner = true,
                Metric::Pictograph(_)
                    if join_emoji && after_joiner && matches!(metric, Metric::Pictograph(_)) =>
                {
                    after_joiner = false
                }
                _ => break,
            }
            previous = current;
            adjacent_regional = false;
            bytes += next.len_utf8();
        }
    }
    Ok((width, &text[..bytes]))
}

fn parse_metrics(args: &[OsString]) -> io::Result<(HashMap<char, Metric>, bool)> {
    let mut widths = HashMap::new();
    let mut join_emoji = false;
    for arg in args {
        if arg == "zwj" {
            join_emoji = true;
            continue;
        }
        let (code, width) = arg
            .to_str()
            .and_then(|s| s.split_once(':'))
            .ok_or_else(invalid)?;
        let c = code
            .parse()
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(invalid)?;
        // Pending bases use zero until Bash supplies their cached width.
        // Such a base can also occur only under a fixed emoji selector.
        let width = match width {
            // Bash sends a spacing mark only in extended-grapheme mode,
            // where GB9a attaches it to the previous display cell.
            // Plain Extend (e.g. ZWNJ) and SpacingMark interrupt GB9c.
            // InCB_Extend and both standard presentation selectors preserve it.
            "s" | "z" => Metric::Extend,
            "e" => Metric::IndicExtend,
            "k" => Metric::Linker,
            "j" => Metric::Joiner,
            "v" => Metric::Variation(None),
            "v1" => Metric::Variation(Some(1)),
            "v2" => Metric::Variation(Some(2)),
            _ => {
                let (kind, width) = match width.as_bytes().split_last() {
                    Some((b'1', kind)) => (kind, 1),
                    Some((b'2', kind)) => (kind, 2),
                    Some((b'?', kind)) => (kind, 0),
                    _ => return Err(invalid()),
                };
                match kind {
                    b"" => Metric::Base(width),
                    b"c" => Metric::Consonant(width),
                    b"p" => Metric::Pictograph(width),
                    b"r" => Metric::Regional(width),
                    b"L" => Metric::Hangul(Hangul::L, width),
                    b"V" => Metric::Hangul(Hangul::V, width),
                    b"T" => Metric::Hangul(Hangul::T, width),
                    b"LV" => Metric::Hangul(Hangul::Lv, width),
                    b"LVT" => Metric::Hangul(Hangul::Lvt, width),
                    _ => return Err(invalid()),
                }
            }
        };
        widths.insert(c, width);
    }
    Ok((widths, join_emoji))
}

// A fixed emoji presentation bypasses Bash's width cache. Otherwise the
// first lookup sets the width used by every subsequent lookup of that base.
fn width_request(
    cluster: &str,
    metrics: &HashMap<char, Metric>,
    text_selector: bool,
) -> Option<char> {
    for mark in cluster.chars().rev() {
        if let Some(Metric::Variation(fixed)) = metrics.get(&mark) {
            return if fixed.is_some() {
                None
            } else if mark == '\u{fe0e}' && text_selector {
                Some('t')
            } else {
                Some('n')
            };
        }
    }
    Some('n')
}

fn width_plan(text: &str, args: &[OsString], output: &mut impl Write) -> io::Result<()> {
    let (flag, args) = args.split_first().ok_or_else(invalid)?;
    let text_selector = match flag.to_str() {
        Some("tpvs") => true,
        Some("normal") => false,
        _ => return Err(invalid()),
    };
    let (metrics, join_emoji) = parse_metrics(args)?;
    let mut seen = HashSet::new();
    let mut width_lookups = Vec::new();
    let mut rest = text;
    let mut remaining = 256;
    while let Some(base) = rest.chars().next() {
        let cluster = if matches!(base, '\t' | '\n') {
            &rest[..1]
        } else {
            grapheme(rest, base, &metrics, join_emoji)?.1
        };
        let len = cluster.chars().count();
        if matches!(
            metrics.get(&base),
            Some(
                Metric::Base(0)
                    | Metric::Pictograph(0)
                    | Metric::Regional(0)
                    | Metric::Hangul(_, 0)
                    | Metric::Consonant(0)
            )
        ) && !seen.contains(&base)
        {
            // Bash first measures the part visible in its 256-character
            // window. A selector outside the window can change the retry.
            let first = cluster
                .char_indices()
                .nth(remaining)
                .and_then(|(end, _)| width_request(&cluster[..end], &metrics, text_selector));
            if let Some(lookup) = first.or_else(|| width_request(cluster, &metrics, text_selector))
            {
                width_lookups.push((base, lookup));
                seen.insert(base);
            }
        }
        rest = &rest[cluster.len()..];
        // match also decodes an empty string at the end of its window.
        if !base.is_ascii() && (len >= remaining || rest.is_empty()) && seen.insert('\0') {
            writeln!(output, "0:a")?;
        }
        if let Some(next) = rest.as_bytes().first().copied().filter(u8::is_ascii) {
            // Both match and extend-ascii classify the first character after
            // a cluster. A plain ASCII run also retries extend-ascii on the
            // full input when a tab or LF falls just outside its window.
            let window_control = len == remaining
                && (base.is_ascii_graphic() || base == ' ')
                && matches!(next, b'\n' | b'\t');
            if (!base.is_ascii() || len > 1 || window_control) && seen.insert(char::from(next)) {
                writeln!(output, "{next}:a")?;
            }
        }
        remaining = if len >= remaining {
            256
        } else {
            remaining - len
        };
    }
    for (base, lookup) in width_lookups {
        writeln!(output, "{}:{}", u32::from(base), lookup)?;
    }
    writeln!(output, "width-plan-v2:{}", seen.len())
}

// ble.sh stores parameterized terminal capabilities with literal %d slots.
fn append_parameter(output: &mut Vec<u8>, mut capability: &[u8], count: usize) {
    while let Some(i) = capability.windows(2).position(|s| s == b"%d") {
        output.extend_from_slice(&capability[..i]);
        write!(output, "{count}").unwrap(); // Vec writes are infallible
        capability = &capability[i + 2..];
    }
    output.extend_from_slice(capability);
}

struct RelativeMotion<'a> {
    left: &'a [u8],
    down: &'a [u8],
    erase: &'a [u8],
}

impl RelativeMotion<'_> {
    fn newline(&self, glyph: &mut Vec<u8>, column: usize, columns: usize) {
        let remaining = columns - column;
        let from = if self.erase.is_empty() {
            glyph.resize(glyph.len() + remaining, b' ');
            columns
        } else {
            append_parameter(glyph, self.erase, remaining);
            column
        };
        append_parameter(glyph, self.left, from);
        glyph.extend_from_slice(self.down);
    }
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
    let (relative, args) = match args {
        [flag, left, down, erase, rest @ ..] if flag == "--relative" => (
            Some(RelativeMotion {
                left: left.as_encoded_bytes(),
                down: down.as_encoded_bytes(),
                erase: erase.as_encoded_bytes(),
            }),
            rest,
        ),
        _ => (None, args),
    };
    let [cols, x, y, xenl, tab, offset, newline, cr, erase1, width_args @ ..] = args else {
        return Err(invalid());
    };
    let cols = number(cols)?;
    let mut x = number(x)?;
    let mut y = number(y)?;
    let tab = number(tab)?;
    let offset = number(offset)?;
    let xenl = number(xenl)? != 0;
    let newline = newline.as_encoded_bytes();
    let cr = cr.as_encoded_bytes();
    let wrap = |glyph: &mut Vec<u8>, column: usize| {
        if let Some(motion) = &relative {
            if column != 0 {
                append_parameter(glyph, motion.left, column);
            }
            glyph.extend_from_slice(motion.down);
            true
        } else {
            if xenl {
                glyph.extend_from_slice(cr);
            }
            xenl
        }
    };
    let erase1 = erase1.as_encoded_bytes();
    if cols < 2 || x >= cols || cols > 65535 || !(1..=256).contains(&tab) {
        return Err(invalid());
    }
    if y.checked_add(text.len()).is_none() || offset.checked_add(text.len()).is_none() {
        return Err(invalid());
    }
    let (widths, join_emoji) = parse_metrics(width_args)?;

    // Position records, displayed glyphs, plain highlighting glyphs and
    // changed indices are contiguous sections for Bash's mapfile -d ''.
    let mut glyphs = Vec::new();
    let mut plain = Vec::new();
    let mut changes = Vec::new();
    let spaces = vec![b' '; tab];
    let mut size = 0;
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        let mut cluster = &rest[..c.len_utf8()];
        let mut changed = false;
        let mut wrapping = 0;
        match c {
            '\n' => {
                if let Some(motion) = &relative {
                    motion.newline(&mut glyphs, x, cols);
                    changed = true;
                } else {
                    glyphs.extend_from_slice(newline);
                }
                plain.extend_from_slice(newline);
                y += 1;
                x = 0;
            }
            '\t' => {
                plain.extend_from_slice(&spaces);
                if x + 1 >= cols {
                    glyphs.push(b' ');
                    changed = wrap(&mut glyphs, x);
                    y += 1;
                    x = 0;
                } else {
                    let next = ((x / tab + 1) * tab).min(cols - 1);
                    let width = next - x;
                    glyphs.extend_from_slice(&spaces[..width]);
                    changed = width != tab;
                    x = next;
                }
            }
            _ => {
                let (width, grapheme_text) = grapheme(rest, c, &widths, join_emoji)?;
                if width == 0 {
                    return Err(invalid());
                }
                cluster = grapheme_text;
                if x + width > cols {
                    // Width two at the last column: clear the spare cell, then wrap.
                    glyphs.extend_from_slice(erase1);
                    wrap(&mut glyphs, cols);
                    y += 1;
                    x = 0;
                    changed = true;
                    wrapping = 1;
                }
                let base = &rest.as_bytes()[..c.len_utf8()];
                glyphs.extend_from_slice(if c.is_ascii() {
                    base
                } else {
                    cluster.as_bytes()
                });
                plain.extend_from_slice(base);
                x += width;
                if x == cols {
                    changed |= wrap(&mut glyphs, x);
                    y += 1;
                    x = 0;
                }
            }
        }
        write!(output, "{x} {y} {wrapping}\0")?;
        glyphs.push(0);
        plain.push(0);
        if changed {
            write!(changes, "{}\0", offset + size)?;
        }
        size += 1;
        for mark in cluster[c.len_utf8()..].chars() {
            write!(output, "{x} {y} 0\0")?;
            glyphs.push(0);
            let mut buf = [0; 4];
            plain.extend_from_slice(mark.encode_utf8(&mut buf).as_bytes());
            plain.push(0);
            size += 1;
        }
        rest = &rest[cluster.len()..];
    }
    output.write_all(&glyphs)?;
    output.write_all(&plain)?;
    output.write_all(&changes)?;
    write!(output, "layout-v1:{size}\0")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_newlines_erase_only_the_editable_columns() {
        let mut motion = RelativeMotion {
            left: b"L%d",
            down: b"D",
            erase: b"E%d/%d",
        };
        let mut out = Vec::new();
        motion.newline(&mut out, 2, 5);
        motion.newline(&mut out, 0, 5);
        motion.erase = b"";
        motion.newline(&mut out, 2, 5);
        assert_eq!(out, b"E3/3L2DE5/5L0D   L5D");
    }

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

    #[test]
    fn plan_preserves_the_first_lookup_and_skips_fixed_presentations() {
        let args = ["tpvs", "128578:p?", "128640:p?", "65038:v", "65039:v1"].map(OsString::from);
        let mut output = Vec::new();
        width_plan("🚀️ 🙂️ 🙂︎ 🙂", &args, &mut output).unwrap();
        assert_eq!(output, b"32:a\n0:a\n128578:t\nwidth-plan-v2:3\n");

        // The base is in the last cell of Bash's window. It is measured
        // once without its selector, then again with the full cluster.
        output.clear();
        let text = format!("{}🙂️ 🙂︎", "a".repeat(255));
        width_plan(&text, &args, &mut output).unwrap();
        assert_eq!(output, b"0:a\n32:a\n128578:n\nwidth-plan-v2:3\n");
    }

    #[test]
    fn plan_tracks_ascii_lookahead_at_window_and_cluster_boundaries() {
        let args = ["normal", "128578:p?", "65039:v2", "769:e"].map(OsString::from);
        for (padding, control) in [(255, ""), (256, "10:a\n"), (257, "")] {
            let text = format!("{}\n🙂️-a\u{301}\\🙂\tplain\tend", "x".repeat(padding));
            let mut output = Vec::new();
            width_plan(&text, &args, &mut output).unwrap();
            let count = 4 + usize::from(padding == 256);
            assert_eq!(
                String::from_utf8(output).unwrap(),
                format!("{control}45:a\n92:a\n9:a\n128578:n\nwidth-plan-v2:{count}\n")
            );
        }
    }

    #[test]
    fn indic_conjuncts_require_a_linker_and_keep_the_first_width() {
        let args = [
            "2325:c2", "2326:c1", "2381:k", "2364:e", "8204:z", "8205:j", "2366:s", "65039:v1",
        ]
        .map(OsString::from);
        let (metrics, _) = parse_metrics(&args).unwrap();
        for (text, width, first) in [
            ("कख", 2, "क"),
            ("क़ख", 2, "क़"),
            ("क़्‍ख़्कख", 2, "क़्‍ख़्क"),
            ("क्‌ख", 2, "क्‌"),
            ("क्ाख", 2, "क्ा"),
            ("क्️ख", 1, "क्️ख"),
            ("क्खख", 2, "क्ख"),
        ] {
            assert_eq!(
                grapheme(text, 'क', &metrics, false).unwrap(),
                (width, first)
            );
        }

        let args = ["normal", "2325:c?", "2326:c?", "2381:k"].map(OsString::from);
        let mut output = Vec::new();
        width_plan("क्ख ", &args, &mut output).unwrap();
        assert_eq!(output, b"32:a\n2325:n\nwidth-plan-v2:2\n");
    }

    #[test]
    fn hangul_clusters_take_the_first_jamos_width() {
        let metrics = [
            "4352:L2",
            "4449:V?",
            "4520:T?",
            "44032:LV2",
            "44033:LVT2",
            "769:e",
        ]
        .map(OsString::from);
        let (metrics, _) = parse_metrics(&metrics).unwrap();
        for (text, first) in [
            ("ᄀ가ᅡᆨᆨ가", "ᄀ가ᅡᆨᆨ"),
            ("ᄀ가ᅡᆨ각", "ᄀ가ᅡᆨ"),
            ("ᄀ각ᆨᅡ", "ᄀ각ᆨ"),
            ("가각", "가"),
            ("각가", "각"),
            ("각\u{301}ᆨ", "각\u{301}"),
        ] {
            assert_eq!(
                grapheme(text, text.chars().next().unwrap(), &metrics, false).unwrap(),
                (2, first)
            );
        }
    }
}
