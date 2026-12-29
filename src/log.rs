//! The file: read it whole, or add one line to it.
//!
//! A line counts once its line break is written, so a run that was stopped while it wrote leaves a
//! torn last line and nothing worse: a reader leaves it out, and the next [`append`] cuts it off. That
//! is the only thing ever removed.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;

use crate::run::{FORMAT, Invalid, Run};

/// The longest line, in bytes.
pub const MAX_LINE: usize = 1 << 20;

/// The largest log that is read, in bytes.
pub const MAX_LOG: u64 = 1 << 28;

/// The runs of a log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log {
    /// The runs, oldest first. A run's number is its place here, from 1; it never changes.
    pub runs: Vec<Run>,
    /// Whether the last line is torn: it has no line break and is not a run. It is not in `runs`.
    pub torn: bool,
}

/// Why a log can't be read or added to. No variant quotes the log.
#[derive(Debug)]
pub enum LogError {
    Io(io::Error),
    /// The log is larger than [`MAX_LOG`].
    TooLarge,
    /// The line is longer than [`MAX_LINE`]; `None` for the run being added.
    LineTooLong(Option<usize>),
    /// The line is not a run in JSON.
    Malformed {
        line: usize,
        column: usize,
    },
    /// The line has a run that is refused; `None` for the run being added.
    Invalid(Option<usize>, Invalid),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let place = |line: &Option<usize>| line.map_or_else(|| "the new run".to_owned(), |line| format!("line {line}"));
        match self {
            Self::Io(err) => err.fmt(f),
            Self::TooLarge => write!(f, "larger than {MAX_LOG} bytes"),
            Self::LineTooLong(line) => write!(f, "{}: longer than {MAX_LINE} bytes", place(line)),
            Self::Malformed { line, column } => write!(f, "line {line}, column {column}: not a run"),
            Self::Invalid(line, err) => write!(f, "{}: {err}", place(line)),
        }
    }
}

impl std::error::Error for LogError {}

impl From<io::Error> for LogError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Reads the log at `path`. A file that isn't there is an error, not an empty log.
pub fn read(path: &Path) -> Result<Log, LogError> {
    let mut file = File::open(path)?;
    file.lock_shared()?;
    parse(&contents(&mut file)?)
}

fn contents(file: &mut File) -> Result<Vec<u8>, LogError> {
    let mut bytes = Vec::new();
    file.take(MAX_LOG + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_LOG { Err(LogError::TooLarge) } else { Ok(bytes) }
}

/// The runs in the bytes of a log. Never panics, whatever they are.
pub fn parse(bytes: &[u8]) -> Result<Log, LogError> {
    let mut log = Log::default();
    for (line, text) in (1..).zip(bytes.split_inclusive(|&b| b == b'\n')) {
        let whole = text.strip_suffix(b"\n");
        match (parse_line(line, whole.unwrap_or(text)), whole) {
            (Ok(run), _) => log.runs.push(run),
            // Only a line that can't be read whole is torn; one of a newer format is not.
            (Err(LogError::Malformed { .. }), None) => log.torn = true,
            (Err(err), _) => return Err(err),
        }
    }
    Ok(log)
}

fn parse_line(line: usize, text: &[u8]) -> Result<Run, LogError> {
    /// Read first, so that a run of a newer format is called that, whatever else is in it.
    #[derive(serde::Deserialize)]
    struct Format {
        format: u32,
    }
    if text.len() > MAX_LINE {
        return Err(LogError::LineTooLong(Some(line)));
    }
    let malformed = |err: serde_json::Error| LogError::Malformed { line, column: err.column() };
    let Format { format } = serde_json::from_slice(text).map_err(malformed)?;
    if format != FORMAT {
        return Err(LogError::Invalid(Some(line), Invalid::Format(format)));
    }
    let run: Run = serde_json::from_slice(text).map_err(malformed)?;
    run.check().map_err(|err| LogError::Invalid(Some(line), err))?;
    Ok(run)
}

/// Adds `run` to the log at `path`, which is made if it isn't there, and returns the run's number.
///
/// Processes that add at the same time wait for each other. The log is read first: one that can't be
/// read is left as it is, and so is one that the run doesn't fit.
pub fn append(path: &Path, run: &Run) -> Result<usize, LogError> {
    run.check().map_err(|err| LogError::Invalid(None, err))?;
    let mut line = serde_json::to_vec(run).map_err(io::Error::from)?;
    if line.len() > MAX_LINE {
        return Err(LogError::LineTooLong(None));
    }
    line.push(b'\n');

    let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    file.lock()?;
    let bytes = contents(&mut file)?;
    let log = parse(&bytes)?;
    let mut end = bytes.len();
    if log.torn {
        end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
    } else if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        line.insert(0, b'\n');
    }
    if (end + line.len()) as u64 > MAX_LOG {
        return Err(LogError::TooLarge);
    }
    file.set_len(end as u64)?;
    file.seek(SeekFrom::Start(end as u64))?;
    file.write_all(&line)?;
    file.sync_all()?;
    Ok(log.runs.len() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{Code, Value};

    fn full() -> Run {
        let mut run = Run::new("tot train", 1_798_550_000);
        run.dataset = Some("sha256:ab".to_owned());
        run.recipe = Some("secret-trees".to_owned());
        run.params.insert("depth".to_owned(), Value::Number(4.0));
        run.params.insert("allow_real".to_owned(), Value::Bool(false));
        run.params.insert("positive".to_owned(), Value::Text("secret".to_owned()));
        run.code = Some(Code { revision: "0123".to_owned(), dirty: Some(true) });
        run.seed = Some(u64::MAX);
        run.metrics.insert("recall".to_owned(), 0.1 + 0.2);
        run.model = Some("sha256:cd".to_owned());
        run
    }

    fn line(run: &Run) -> Vec<u8> {
        let mut line = serde_json::to_vec(run).expect("json");
        line.push(b'\n');
        line
    }

    #[test]
    fn a_run_reads_back_as_it_was_written() {
        let runs = [full(), Run::new("tot eval", 0)];
        let log = parse(&runs.iter().flat_map(line).collect::<Vec<u8>>()).expect("parse");
        assert_eq!(log, Log { runs: runs.to_vec(), torn: false });
        assert_eq!(parse(b"").expect("empty"), Log::default());
    }

    /// The line format is a promise to old logs: this line must be read, and written the same.
    #[test]
    fn format_1_is_this() {
        let text = concat!(
            r#"{"format":1,"time":1798550000,"tool":"tot train","dataset":"sha256:ab","recipe":"secret-trees","#,
            r#""params":{"allow_real":false,"depth":4.0,"positive":"secret"},"code":{"revision":"0123","dirty":true},"#,
            r#""seed":18446744073709551615,"metrics":{"recall":0.30000000000000004},"model":"sha256:cd"}"#,
            "\n"
        );
        assert_eq!(parse(text.as_bytes()).expect("parse").runs, [full()]);
        assert_eq!(String::from_utf8(line(&full())).expect("utf-8"), text);
    }

    #[test]
    fn a_log_cut_anywhere_keeps_every_whole_line() {
        let bytes = [line(&full()), line(&full())].concat();
        let first = line(&full()).len();
        for cut in 0..=bytes.len() {
            let log = parse(&bytes[..cut]).expect("a cut log is read");
            // A run is whole once its last `}` is there, line break or not.
            let whole = usize::from(cut + 1 >= first) + usize::from(cut + 1 >= bytes.len());
            assert_eq!(log.runs.len(), whole, "cut at {cut}");
            assert_eq!(log.torn, cut > 0 && cut + 1 != first && cut != first && cut + 1 < bytes.len(), "cut at {cut}");
        }
    }

    #[test]
    fn a_bad_line_is_an_error_that_names_it_and_does_not_quote_it() {
        let good = line(&full());
        let with = |bad: &str| parse(&[&good, bad.as_bytes(), b"\n", &good].concat()).expect_err("bad line").to_string();
        for bad in [
            "",
            "hunter2",
            "[]",
            "{\"hunter2\":1}",
            r#"{"format":1,"time":0,"tool":"x","hunter2":1}"#,
            r#"{"format":1,"time":-1,"tool":"x"}"#,
        ] {
            let shown = with(bad);
            assert!(shown.starts_with("line 2, column ") && !shown.contains("hunter2"), "{bad}: {shown}");
        }
        assert_eq!(with(r#"{"format":2,"new":[]}"#), "line 2: format 2, and this build reads 1");
        assert!(with(r#"{"format":1,"time":0,"tool":""}"#).starts_with("line 2: tool: "));
        assert!(with(r#"{"format":1,"time":0,"tool":"a\nb"}"#).starts_with("line 2: tool: "));
        assert!(with(&" ".repeat(MAX_LINE + 1)).starts_with("line 2: longer"));
        // The last line of a newer format is not torn: it must not be cut off.
        assert!(parse(br#"{"format":2,"new":[]}"#).is_err());
    }

    /// The reader's other test is `fuzz/`; this one runs with every build.
    #[test]
    fn changed_bytes_never_panic_and_what_is_read_can_be_written() {
        let bytes = [line(&full()), line(&Run::new("tot eval", 0))].concat();
        for at in 0..bytes.len() {
            for new in [0, b'\n', b'"', b'{', b'}', b'9', b'e', b'-', b'\\', 0xff] {
                let mut changed = bytes.clone();
                changed[at] = new;
                if let Ok(log) = parse(&changed) {
                    let again = parse(&log.runs.iter().flat_map(line).collect::<Vec<u8>>()).expect("written again");
                    assert_eq!(again.runs, log.runs);
                }
            }
        }
    }

    #[test]
    fn numbers_that_json_cannot_hold_are_refused_before_the_file_is_touched() {
        let mut run = full();
        run.metrics.insert("recall".to_owned(), f64::NAN);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-directory/log");
        assert_eq!(append(&path, &run).expect_err("refused").to_string(), "the new run: metrics: must be a finite number");
    }
}
