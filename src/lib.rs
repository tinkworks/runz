//! A local record of training and eval runs: a file with one JSON object per line, one line per run,
//! that only grows. Nothing is sent anywhere.
//!
//! [`append`] adds a [`Run`], [`read`] gives them all back, and [`list`] and [`compare`] make Markdown
//! tables of them. The format is in the README ("The log").

mod log;
mod run;
mod table;

pub use log::{Log, LogError, MAX_LINE, MAX_LOG, append, parse, read};
pub use run::{Code, FORMAT, Invalid, Run, Value};
pub use table::{compare, list};
