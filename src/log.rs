//! The file: read it whole, or add one line to it.
//!
//! A process that was stopped while it wrote leaves a torn last line and nothing worse: the start of a
//! run, with no line break. A reader leaves it out, and the next [`append`] cuts it off. That is the
//! only thing ever removed. A last line that is whole counts, with or without its line break, and one
//! that is anything else is an error like any other line: the file may not be a log at all.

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
    /// Whether the last line is torn: the start of a run, cut short. It is not in `runs`.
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
    parse_to(bytes).map(|(log, _)| log)
}

/// The runs in the bytes of a log, and how many of its bytes hold them: all, but for a torn last line
/// and for zeros at the end, which some file systems leave for bytes that never got to the disk.
fn parse_to(bytes: &[u8]) -> Result<(Log, usize), LogError> {
    let zeros = bytes.iter().rev().take_while(|&&b| b == 0).count();
    let bytes = bytes.get(..bytes.len() - zeros).unwrap_or_default();
    let mut log = Log { runs: Vec::new(), torn: false };
    let mut end = 0;
    for (line, text) in (1..).zip(bytes.split_inclusive(|&b| b == b'\n')) {
        let whole = text.strip_suffix(b"\n");
        match parse_line(line, whole.unwrap_or(text)) {
            Ok(run) => log.runs.push(run),
            Err(_) if whole.is_none() && is_torn(text) => {
                log.torn = true;
                break;
            }
            Err(err) => return Err(err),
        }
        end += text.len();
    }
    // Zeros alone are the start of a line of which nothing got to the disk.
    log.torn |= zeros > 0 && end == bytes.len() && (bytes.is_empty() || bytes.ends_with(b"\n"));
    Ok((log, end))
}

/// How every line starts that [`append`] writes.
const START: &[u8] = b"{\"format\":";

/// Whether `text` is a line of a log that was cut short, and not a whole line or some other file.
fn is_torn(text: &[u8]) -> bool {
    if text.len() <= START.len() {
        return START.starts_with(text);
    }
    // To `serde_json` a number that is cut after its point, sign or `e` is wrong, not cut.
    let in_number = matches!(text.last(), Some(b'.' | b'-' | b'+' | b'e' | b'E'));
    let cut_short = |err: serde_json::Error| err.is_eof() || (in_number && err.column() >= text.len());
    text.starts_with(START) && serde_json::from_slice::<serde::de::IgnoredAny>(text).is_err_and(cut_short)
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
/// read is left as it is, and so is one that the run doesn't fit. If the write fails, the file is cut
/// back to what it was.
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
    let (log, end) = parse_to(&bytes)?;
    if end > 0 && bytes.get(end - 1) != Some(&b'\n') {
        line.insert(0, b'\n');
    }
    if (end + line.len()) as u64 > MAX_LOG {
        return Err(LogError::TooLarge);
    }
    file.set_len(end as u64)?;
    file.seek(SeekFrom::Start(end as u64))?;
    if let Err(err) = file.write_all(&line).and_then(|()| file.sync_all()) {
        // Else the run could count although the caller was told that it doesn't, and adds it again.
        let _ = file.set_len(end as u64);
        return Err(err.into());
    }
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
        run.params.insert("depth".to_owned(), Value::Integer(9_007_199_254_740_993));
        run.params.insert("rate".to_owned(), Value::Number(4.0));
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
            r#""params":{"allow_real":false,"depth":9007199254740993,"positive":"secret","rate":4.0},"code":{"revision":"0123","dirty":true},"#,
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
    }

    /// [`append`] cuts a torn line off, so nothing whole and no other file may be taken for one.
    #[test]
    fn a_last_line_that_is_not_the_start_of_a_run_is_not_torn() {
        for other in [
            r#"{"format":2,"new":[]}"#,
            r#"{"format":1,"time":0,"tool":"x","host":"m1"}"#,
            r#"{"trees":[1],"threshold":0.5}"#,
            r#"{"trees":[1"#,
            r#"{"format":1,"time":0,"tool":"x",}"#,
            r#"{"format":1,"time":0,"tool":"x"}}"#,
            r#"{"format":1,"time":0,"tool":"x"}x"#,
            r#"{"format":1,"time":x,"tool":"x"}"#,
            "some text",
            "0",
        ] {
            assert!(parse(other.as_bytes()).is_err(), "{other}");
            assert!(parse(&[&line(&full()), other.as_bytes()].concat()).is_err(), "{other}");
        }
        for torn in [
            &b"{"[..],
            b"{\"format\":1,\"to",
            b"{\"format\":1,\"metrics\":{\"a\":-",
            b"{\"format\":1,\"metrics\":{\"a\":4.",
            b"\0\0\0",
            b"{\"format\":1,\0\0",
        ] {
            assert!(parse(torn).expect("torn").torn);
        }
    }

    #[test]
    fn zeros_after_the_last_run_are_not_part_of_the_log() {
        let whole = line(&full());
        let unbroken = &whole[..whole.len() - 1];
        for (bytes, runs, torn, kept) in [
            ([&whole, &b"\0\0"[..]].concat(), 1, true, whole.len()),
            ([unbroken, b"\0\0"].concat(), 1, false, unbroken.len()),
            ([&whole, &whole[..30], b"\0"].concat(), 1, true, whole.len()),
            (b"\0".to_vec(), 0, true, 0),
        ] {
            let (log, end) = parse_to(&bytes).expect("read");
            assert_eq!((log.runs.len(), log.torn, end), (runs, torn, kept));
        }
        assert!(parse(&[b"\0\n", &whole[..]].concat()).is_err(), "zeros elsewhere are an error");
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
