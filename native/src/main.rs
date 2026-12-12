use std::env;
use std::io;
use std::process::ExitCode;

mod completion;
#[cfg(not(test))]
mod highlight;
#[cfg(test)]
use bash_text::highlight;
#[cfg(not(test))]
mod layout;
#[cfg(test)]
use bash_text::layout;
mod layout_cli;
mod menu;
#[cfg(not(test))]
mod paste;
#[cfg(test)]
use bash_text::paste;
mod syntax;
#[cfg(test)]
#[path = "../bash-text.rs"]
mod bash_text;

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let args: Vec<_> = args.collect();
    match command.as_deref().and_then(|s| s.to_str()) {
        Some("complete") => completion::run(&args),
        Some("highlight") => highlight::run(&args),
        Some("layout") => layout_cli::run(&args),
        Some("paste-read") if args.is_empty() => paste::read_terminal(false),
        Some("paste-read") if args.as_slice() == ["codes"] => paste::read_terminal(true),
        Some("paste") if args.is_empty() => paste::run(),
        Some("paste-text") if args.is_empty() => paste::insert_text(),
        Some("syntax") => syntax::run(&args),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown command",
        )),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ble-native: {error}");
            ExitCode::FAILURE
        }
    }
}
