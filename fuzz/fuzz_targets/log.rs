//! Any bytes as a log: the reader never panics, and the tables of what it reads don't either.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(log) = runz::parse(bytes) else { return };
    let runs: Vec<_> = (1..).zip(&log.runs).collect();
    let rows = runz::list(&runs).lines().count();
    assert_eq!(rows, runs.len() + 2);
    if let (Some(&first), Some(&last)) = (runs.first(), runs.last()) {
        let _ = runz::compare(first, last);
    }
});
