use std::{env, fs, path::PathBuf};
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
}
