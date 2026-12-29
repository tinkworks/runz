//! A local run tracker in Rust: an append-only record of training and eval runs, and a command that compares them.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use runz::Run;

/// Exit codes: 0 done, 1 no such run, 2 a wrong command line, 3 the log can't be read.
#[derive(Parser)]
#[command(name = "runz", version, about)]
struct Cli {
    /// The log.
    #[arg(long, global = true, env = "RUNZ_LOG", value_name = "FILE")]
    log: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the runs, oldest first, as a Markdown table.
    List {
        /// Only the runs of this tool, such as `tot train`.
        #[arg(long)]
        tool: Option<String>,
        /// Only the newest N.
        #[arg(long, value_name = "N")]
        last: Option<usize>,
    },
    /// Compare two runs, by their numbers in the list: what differs, and every metric.
    Compare { a: usize, b: usize },
}

const NO_SUCH_RUN: u8 = 1;
const USAGE: u8 = 2;
const UNREADABLE: u8 = 3;

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("runz: {message}");
            ExitCode::from(code)
        }
    }
}

fn run(cli: Cli) -> Result<(), (u8, String)> {
    let path = cli.log.ok_or((USAGE, "no log: pass --log FILE or set RUNZ_LOG".to_owned()))?;
    let log = runz::read(&path).map_err(|err| (UNREADABLE, format!("{}: {err}", path.display())))?;
    if log.torn {
        eprintln!("runz: {}: the last line is torn and left out", path.display());
    }
    let out = match cli.command {
        Command::List { tool, last } => {
            let mut runs: Vec<(usize, &Run)> =
                (1..).zip(&log.runs).filter(|(_, run)| tool.as_ref().is_none_or(|tool| *tool == run.tool)).collect();
            runs.drain(..runs.len().saturating_sub(last.unwrap_or(usize::MAX)));
            if runs.is_empty() {
                return Err((NO_SUCH_RUN, format!("{}: no such run", path.display())));
            }
            runz::list(&runs)
        }
        Command::Compare { a, b } => {
            let find = |number: usize| {
                let run = number.checked_sub(1).and_then(|at| log.runs.get(at));
                run.map(|run| (number, run)).ok_or_else(|| (NO_SUCH_RUN, format!("no run {number}: the log has {}", log.runs.len())))
            };
            runz::compare(find(a)?, find(b)?)
        }
    };
    // A reader that has seen enough (`| head`) is no error.
    match std::io::stdout().write_all(out.as_bytes()) {
        Err(err) if err.kind() != std::io::ErrorKind::BrokenPipe => Err((UNREADABLE, format!("stdout: {err}"))),
        _ => Ok(()),
    }
}
