#![forbid(unsafe_code)]

use std::env;
use std::process;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "version") => {
            println!("wirelog {}", env!("CARGO_PKG_VERSION"));
        }
        Some("--help" | "-h" | "help") | None => {
            println!("wirelog {}", env!("CARGO_PKG_VERSION"));
            println!("Usage: wirelog <version|validate|compact|merge|query> [options]");
        }
        Some(other) => {
            eprintln!("unknown subcommand: {other}");
            process::exit(2);
        }
    }
}
