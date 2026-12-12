use std::collections::BTreeMap;
use std::io::{self, Write};

pub fn write_changes(changes: Vec<(usize, &str)>, out: &mut impl Write) -> io::Result<()> {
    if changes.len() < 128 {
        for (i, color) in changes {
            writeln!(out, "{i} {color}")?;
        }
    } else {
        // Bash resolves each terminal-specific SGR in first-use order. A
        // second pass can then compose thousands of glyphs without a shell
        // array assignment at each transition.
        let mut palette = BTreeMap::new();
        write!(out, "styles")?;
        for &(_, color) in &changes {
            let index = palette.len();
            if let std::collections::btree_map::Entry::Vacant(entry) = palette.entry(color) {
                entry.insert(index);
                write!(out, " {color}")?;
            }
        }
        writeln!(out)?;
        for (i, color) in changes {
            write!(out, "{i} {} ", palette[color])?;
        }
        writeln!(out)?;
    }
    Ok(())
}
