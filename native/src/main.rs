use std::env;
use std::io;
use std::process::ExitCode;

mod completion;
mod layout;
mod paste;

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let args: Vec<_> = args.collect();
    match command.as_deref().and_then(|s| s.to_str()) {
        Some("complete") => completion::run(&args),
        Some("layout") => layout::run(&args),
        Some("paste") if args.is_empty() => paste::run(),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "unknown command")),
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
