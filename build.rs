use std::{collections::BTreeMap, env, fs, path::PathBuf};

// Use the same isolated entries and range defaults as the Bash character
// table. The compact-paste probe only needs three kinds of non-base cells.
fn compact_breaks() -> String {
    let path = "src/canvas.GraphemeClusterBreak.sh";
    println!("cargo:rerun-if-changed={path}");
    let source = fs::read_to_string(path).expect("read grapheme break properties");
    let array = |name: &str| {
        source
            .split_once(&format!("_ble_unicode_GraphemeClusterBreak{name}=(\n"))
            .expect("grapheme array")
            .1
            .split_once("\n)")
            .expect("end of grapheme array")
            .0
    };
    let mut classes = BTreeMap::new();
    for line in source.lines().take_while(|line| !line.ends_with("=(")) {
        let (name, id) = line
            .trim_start_matches("_ble_unicode_GraphemeClusterBreak_")
            .split_once('=')
            .expect("grapheme class");
        let kind = match name {
            "Control" | "Prepend" | "HighSurrogate" | "LowSurrogate" | "InCB_Consonant" => {
                "Unsupported"
            }
            "Extend" | "InCB_Extend" | "InCB_Linker" | "SpacingMark" => "Mark",
            "ZWJ" => "Joiner",
            _ => "Base",
        };
        classes.insert(id, kind);
    }
    let mut entries = BTreeMap::new();
    for entry in array("")
        .lines()
        .filter(|s| !s.trim_start().starts_with('#'))
        .flat_map(str::split_whitespace)
    {
        let (code, id) = entry
            .trim_start_matches('[')
            .split_once("]=")
            .expect("break entry");
        entries.insert(code.parse::<usize>().expect("scalar"), classes[id]);
    }
    let ranges: BTreeMap<usize, &str> = array("_ranges")
        .split_whitespace()
        .map(|s| {
            let start = s.parse().expect("grapheme range");
            (start, entries.get(&start).copied().unwrap_or("Base"))
        })
        .collect();
    let mut breaks = ranges.clone();
    for (code, kind) in entries {
        breaks.insert(code, kind);
        // Restore the containing range after a one-character override.
        breaks.entry(code + 1).or_insert_with(|| {
            *ranges
                .range(..=code + 1)
                .next_back()
                .expect("range at zero")
                .1
        });
    }
    let mut table = String::from("const COMPACT_BREAKS: &[(u32, CompactBreak)] = &[\n");
    let mut previous = None;
    for (code, kind) in breaks {
        if previous != Some(kind) {
            table.push_str(&format!("({code},CompactBreak::{kind}),\n"));
            previous = Some(kind);
        }
    }
    table.push_str("];\n");
    table
}

fn main() {
    let path = "lib/core-syntax-ctx.def";
    println!("cargo:rerun-if-changed={path}");
    let src = fs::read_to_string(path).expect("read ble.sh syntax constants");
    let mut rust = String::new();
    for line in src.lines() {
        let mut words = line.split_ascii_whitespace();
        let Some(name) = words.next() else {
            continue;
        };
        if name.starts_with("CTX_") || name.starts_with("ATTR_") {
            let value: i64 = words
                .next()
                .expect("context value")
                .parse()
                .expect("integer context value");
            rust.push_str(&format!("pub const {name}:i64={value};\n"));
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"))
            .join("syntax_ids.rs"),
        rust,
    )
    .expect("write syntax constants");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("compact_breaks.rs"),
        compact_breaks(),
    )
    .expect("write compact layout properties");
}
