//! Markdown tables of runs, to read in a terminal and to paste into a document.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::run::{Code, Run};

/// How much of a hash a list shows, in characters; [`compare`] shows it whole.
const SHORT: usize = 12;

/// A table of `runs`, each with its number: one row per run and one column per metric.
pub fn list(runs: &[(usize, &Run)]) -> String {
    let metrics: BTreeSet<&str> = runs.iter().flat_map(|(_, run)| run.metrics.keys()).map(String::as_str).collect();
    let mut head: Vec<String> = ["run", "time (UTC)", "tool", "recipe", "dataset", "code", "model"].map(str::to_owned).to_vec();
    head.extend(metrics.iter().map(|&name| name.to_owned()));
    let rows = runs.iter().map(|(number, run)| {
        let id = |id: Option<&String>| id.map(|id| short(id)).unwrap_or_default();
        let code = run.code.as_ref().map(|code| Code { revision: short(&code.revision), ..code.clone() }.to_string());
        let mut row = vec![
            number.to_string(),
            utc(run.time),
            run.tool.clone(),
            id(run.recipe.as_ref()),
            id(run.dataset.as_ref()),
            code.unwrap_or_default(),
            id(run.model.as_ref()),
        ];
        row.extend(metrics.iter().map(|&name| run.metrics.get(name).map(ToString::to_string).unwrap_or_default()));
        row
    });
    table(&head, rows)
}

/// A table of two runs, each with its number: what differs, then every metric with its change.
/// Parameters and metrics are named as in the log, `params.<name>` and `metrics.<name>`.
pub fn compare(a: (usize, &Run), b: (usize, &Run)) -> String {
    let ((a_number, a), (b_number, b)) = (a, b);
    let mut rows = vec![vec!["time (UTC)".to_owned(), utc(a.time), utc(b.time), String::new()]];
    differ(&mut rows, "tool", Some(&a.tool), Some(&b.tool));
    differ(&mut rows, "recipe", a.recipe.as_ref(), b.recipe.as_ref());
    differ(&mut rows, "dataset", a.dataset.as_ref(), b.dataset.as_ref());
    differ(&mut rows, "code", a.code.as_ref(), b.code.as_ref());
    differ(&mut rows, "seed", a.seed.as_ref(), b.seed.as_ref());
    differ(&mut rows, "model", a.model.as_ref(), b.model.as_ref());
    for name in a.params.keys().chain(b.params.keys()).collect::<BTreeSet<_>>() {
        differ(&mut rows, &format!("params.{name}"), a.params.get(name), b.params.get(name));
    }
    for name in a.metrics.keys().chain(b.metrics.keys()).collect::<BTreeSet<_>>() {
        let (a, b) = (a.metrics.get(name), b.metrics.get(name));
        let change = a.zip(b).map(|(a, b)| change(*a, *b)).unwrap_or_default();
        rows.push(vec![format!("metrics.{name}"), shown(a), shown(b), change]);
    }
    table(&[String::new(), format!("run {a_number}"), format!("run {b_number}"), "change".to_owned()], rows.into_iter())
}

/// Adds a row if `a` and `b` differ; if they look the same all the same (the text `4` and the number 4), as JSON.
fn differ<T: PartialEq + ToString + serde::Serialize>(rows: &mut Vec<Vec<String>>, name: &str, a: Option<&T>, b: Option<&T>) {
    if a == b {
        return;
    }
    let mut row = vec![name.to_owned(), shown(a), shown(b), String::new()];
    if let [_, a_shown, b_shown, _] = &mut row[..]
        && a_shown == b_shown
    {
        *a_shown = serde_json::to_string(&a).unwrap_or_default();
        *b_shown = serde_json::to_string(&b).unwrap_or_default();
    }
    rows.push(row);
}

fn shown<T: ToString>(value: Option<&T>) -> String {
    value.map(ToString::to_string).unwrap_or_default()
}

/// `b - a` with its sign, to 6 digits or to the last whole number: more would show the rounding of the
/// subtraction.
fn change(a: f64, b: f64) -> String {
    let change = b - a;
    if change == 0.0 {
        return "0".to_owned();
    }
    let rounded = if change.abs() >= 1e5 { change.round() } else { format!("{change:.5e}").parse().unwrap_or(change) };
    format!("{rounded:+}")
}

/// The start of a hash; anything else, such as a recipe's name, is kept whole.
fn short(id: &str) -> String {
    let hash = id.strip_prefix("sha256:").unwrap_or(id);
    if matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        hash.chars().take(SHORT).collect()
    } else {
        id.to_owned()
    }
}

/// `text` with a `\` before each character that Markdown would not show as it is. A `_` inside a word is
/// shown as it is.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let in_word = before.is_some_and(char::is_alphanumeric) && rest.peek().is_some_and(|c| c.is_alphanumeric());
        if matches!(c, '\\' | '|' | '<' | '&' | '*' | '`' | '[' | ']' | '~') || (c == '_' && !in_word) {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
    out
}

fn table(head: &[String], rows: impl Iterator<Item = Vec<String>>) -> String {
    let mut cells: Vec<Vec<String>> = vec![head.to_vec()];
    cells.extend(rows);
    for cell in cells.iter_mut().flatten() {
        *cell = escape(cell);
    }
    let widths: Vec<usize> = (0..head.len())
        .map(|column| cells.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max().unwrap_or(0).max(3))
        .collect();
    let mut out = String::new();
    for (at, row) in cells.iter().enumerate() {
        for (cell, &width) in row.iter().zip(&widths) {
            let _ = write!(out, "| {cell:width$} ");
        }
        out.push_str("|\n");
        if at == 0 {
            for &width in &widths {
                let _ = write!(out, "| {:-<width$} ", "");
            }
            out.push_str("|\n");
        }
    }
    out
}

/// `2026-12-29 13:28` for seconds since 1970, in the Gregorian calendar.
fn utc(time: u64) -> String {
    let (days, seconds) = (time / 86_400, time % 86_400);
    // Days since 0000-03-01, so that a leap day is the last of its year (Howard Hinnant's
    // `civil_from_days`). `u64::MAX` seconds is far below the largest number of days.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    format!("{:04}-{month:02}-{date:02} {:02}:{:02}", era * 400 + year + next, seconds / 3_600, seconds % 3_600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::Value;

    #[test]
    fn times_are_dates_in_utc() {
        for (time, shown) in [
            (0, "1970-01-01 00:00"),
            (951_782_399, "2000-02-28 23:59"),
            (951_782_400, "2000-02-29 00:00"),
            (951_868_800, "2000-03-01 00:00"),
            (1_798_550_939, "2026-12-29 13:28"),
            (4_107_542_400, "2100-03-01 00:00"),
        ] {
            assert_eq!(utc(time), shown);
        }
        utc(u64::MAX);
    }

    #[test]
    fn a_list_has_a_column_for_each_metric_and_short_ids() {
        let mut a = Run::new("tot train", 0);
        a.model = Some(format!("sha256:{}", "ab".repeat(32)));
        a.metrics.insert("recall".to_owned(), 0.5);
        let mut b = Run::new("a|b", 0);
        b.recipe = Some("secret-trees-long-name".to_owned());
        b.metrics.insert("f1".to_owned(), 1.0);
        assert_eq!(
            list(&[(1, &a), (12, &b)]),
            "\
| run | time (UTC)       | tool      | recipe                 | dataset | code | model        | f1  | recall |
| --- | ---------------- | --------- | ---------------------- | ------- | ---- | ------------ | --- | ------ |
| 1   | 1970-01-01 00:00 | tot train |                        |         |      | abababababab |     | 0.5    |
| 12  | 1970-01-01 00:00 | a\\|b      | secret-trees-long-name |         |      |              | 1   |        |
"
        );
    }

    #[test]
    fn a_comparison_shows_what_differs_and_every_metric() {
        let mut a = Run::new("tot eval", 0);
        a.dataset = Some("same".to_owned());
        a.params.insert("depth".to_owned(), Value::Number(4.0));
        a.metrics.extend([("recall".to_owned(), 0.1), ("same".to_owned(), 1.0), ("gone".to_owned(), 2.0)]);
        let mut b = a.clone();
        b.params.insert("depth".to_owned(), Value::Number(6.0));
        b.metrics.remove("gone");
        b.metrics.insert("recall".to_owned(), 0.3);
        assert_eq!(
            compare((1, &a), (2, &b)),
            "\
|                | run 1            | run 2            | change |
| -------------- | ---------------- | ---------------- | ------ |
| time (UTC)     | 1970-01-01 00:00 | 1970-01-01 00:00 |        |
| params.depth   | 4                | 6                |        |
| metrics.gone   | 2                |                  |        |
| metrics.recall | 0.1              | 0.3              | +0.2   |
| metrics.same   | 1                | 1                | 0      |
"
        );
    }

    #[test]
    fn a_comparison_hides_no_difference_that_looks_like_none() {
        let mut a = Run::new("tot eval", 0);
        a.params.insert("depth".to_owned(), Value::Text("4".to_owned()));
        a.code = Some(Code { revision: "ab".to_owned(), dirty: None });
        let mut b = a.clone();
        b.params.insert("depth".to_owned(), Value::Integer(4));
        b.code = Some(Code { revision: "ab".to_owned(), dirty: Some(false) });
        let table = compare((1, &a), (2, &b));
        for cell in [r#"| "4" "#, "| 4 ", "| ab (changed or not: unknown) ", "| ab  "] {
            assert!(table.contains(cell), "{cell}: {table}");
        }
    }

    #[test]
    fn a_change_is_exact_for_whole_numbers_and_shows_no_rounding() {
        for (a, b, shown) in [
            (1_000_000.0, 2_234_567.0, "+1234567"),
            (0.1, 0.3, "+0.2"),
            (0.3, 0.1, "-0.2"),
            (5.0, 5.0, "0"),
            (0.0, 1e-9, "+0.000000001"),
            (0.0, 99_999.5, "+99999.5"),
        ] {
            assert_eq!(change(a, b), shown);
        }
    }

    #[test]
    fn only_a_hash_is_cut() {
        for id in ["20261229132801", "secret-trees.json", "sha256:short", ""] {
            assert_eq!(short(id), id);
        }
        assert_eq!(short(&"ab".repeat(20)), "abababababab");
    }

    #[test]
    fn markdown_shows_a_cell_as_it_is() {
        assert_eq!(escape(r"a|b\c <secret> *x* `y` [z] &lt; ~w~"), r"a\|b\\c \<secret> \*x\* \`y\` \[z\] \&lt; \~w\~");
        assert_eq!(escape("roc_auc _x_"), r"roc_auc \_x\_");
    }
}
