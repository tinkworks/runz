//! Runs the built binary the way CI does.

use std::path::{Path, PathBuf};
use std::process::Command;

use runz::Run;

#[test]
fn prints_its_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_runz")).arg("--version").output().expect("run runz");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), concat!("runz ", env!("CARGO_PKG_VERSION")));
}

/// A log of its own in the build's scratch directory, removed at the end, on a panic too.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn runz(log: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_runz")).args(args).env("RUNZ_LOG", log).output().expect("run runz");
    (out.status.code(), String::from_utf8(out.stdout).expect("utf-8"), String::from_utf8(out.stderr).expect("utf-8"))
}

fn eval(recall: f64) -> Run {
    let mut run = Run::new("tot eval", 0);
    run.metrics.insert("recall".to_owned(), recall);
    run
}

#[test]
fn runs_that_were_added_are_listed_and_compared() {
    let log = Scratch::new("listed");
    assert_eq!(runz::append(&log.0, &Run::new("tot train", 0)).expect("append"), 1);
    assert_eq!(runz::append(&log.0, &eval(0.5)).expect("append"), 2);
    assert_eq!(runz::append(&log.0, &eval(0.75)).expect("append"), 3);

    let numbers = |args: &[&str]| -> Vec<String> {
        let (code, out, err) = runz(&log.0, args);
        assert_eq!((code, err.as_str()), (Some(0), ""));
        out.lines().skip(2).map(|row| row.split('|').nth(1).expect("a number").trim().to_owned()).collect()
    };
    assert_eq!(numbers(&["list"]), ["1", "2", "3"]);
    assert_eq!(numbers(&["list", "--tool", "tot eval"]), ["2", "3"]);
    assert_eq!(numbers(&["list", "--last", "1"]), ["3"]);
    let (code, out, _) = runz(&log.0, &["compare", "2", "3"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("+0.25"), "{out}");
}

#[test]
fn nothing_found_and_an_unreadable_log_have_their_own_exit_codes() {
    let log = Scratch::new("codes");
    assert_eq!(runz(&log.0, &["list"]).0, Some(3), "no file");
    runz::append(&log.0, &eval(0.5)).expect("append");
    assert_eq!(runz(&log.0, &["list", "--tool", "other"]).0, Some(1));
    assert_eq!(runz(&log.0, &["compare", "1", "2"]).0, Some(1));
    assert_eq!(runz(&log.0, &["compare", "0", "1"]).0, Some(1));
    assert_eq!(runz(&log.0, &["compare", "x", "1"]).0, Some(2));

    let broken = [b"not a run\n", std::fs::read(&log.0).expect("read").as_slice()].concat();
    std::fs::write(&log.0, &broken).expect("write");
    assert_eq!(runz(&log.0, &["list"]).0, Some(3));
    runz::append(&log.0, &eval(0.5)).expect_err("a broken log is not added to");
    assert_eq!(std::fs::read(&log.0).expect("read"), broken);
}

#[test]
fn a_torn_last_line_is_left_out_and_cut_off_by_the_next_run() {
    let log = Scratch::new("torn");
    runz::append(&log.0, &eval(0.5)).expect("append");
    let whole = std::fs::read(&log.0).expect("read");
    std::fs::write(&log.0, [&whole, &whole[..20]].concat()).expect("write");
    let (code, out, err) = runz(&log.0, &["list"]);
    assert_eq!((code, out.lines().count()), (Some(0), 3));
    assert!(err.contains("torn"), "{err}");
    assert_eq!(runz::append(&log.0, &eval(0.5)).expect("append"), 2);
    assert_eq!(std::fs::read(&log.0).expect("read"), whole.repeat(2));

    // A run that lacks only its line break is kept.
    std::fs::write(&log.0, &whole[..whole.len() - 1]).expect("write");
    assert_eq!(runz::append(&log.0, &eval(0.5)).expect("append"), 2);
    assert_eq!(std::fs::read(&log.0).expect("read"), whole.repeat(2));
}

#[test]
fn runs_added_at_the_same_time_are_all_kept() {
    let log = Scratch::new("together");
    let mut numbers: Vec<usize> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| (0..10).map(|_| runz::append(&log.0, &eval(0.5)).expect("append")).collect::<Vec<_>>()))
            .collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("join")).collect()
    });
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=80).collect::<Vec<_>>());
    assert_eq!(runz::read(&log.0).expect("read").runs.len(), 80);
}

/// A mixed-up path must not cost the file it names.
#[test]
fn a_file_that_is_not_a_log_is_left_as_it_is() {
    let log = Scratch::new("other");
    for other in [r#"{"trees":[1],"threshold":0.5}"#, r#"{"format":1,"time":0,"tool":"x","host":"m1"}"#, "notes"] {
        std::fs::write(&log.0, other).expect("write");
        runz::append(&log.0, &eval(0.5)).expect_err("not a log");
        assert_eq!(std::fs::read_to_string(&log.0).expect("read"), other);
    }
}
