//! A local run tracker in Rust: an append-only record of training and eval runs, and a command that compares them.

use std::process::ExitCode;

use clap::Parser;

#[derive(Parser)]
#[command(name = "runz", version, about)]
struct Cli {}

fn main() -> ExitCode {
    let Cli {} = Cli::parse();
    ExitCode::SUCCESS
}
