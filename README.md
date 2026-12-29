# runz

A local run tracker in Rust: an append-only record of training and eval runs, and a command that compares them.

A number in a document is worth what you can say about the run that made it. A program adds one line to
a file for each run: the dataset, the recipe, the code, the seed, the metrics and the hash of the model.
Nothing is sent anywhere.

```console
$ export RUNZ_LOG=runs.jsonl
$ runz list --tool "tot eval" --last 5
$ runz compare 12 14
```

Both print Markdown tables, ready to paste into a document. `list` gives each run its number, which
never changes; `compare` shows what differs between two runs and the change of every metric.

| Exit code | Meaning |
| --- | --- |
| 0 | done |
| 1 | no such run |
| 2 | a wrong command line |
| 3 | the log can't be read, or the output can't be written |

## Adding runs

From Rust, with the `runz` library:

```rust
let mut run = runz::Run::new("tot eval", seconds_since_1970);
run.dataset = Some(dataset_id);
run.metrics.insert("recall".to_owned(), 0.998);
let number = runz::append(Path::new("runs.jsonl"), &run)?;
```

Processes that add at the same time wait for each other. Every field but the tool and the time may be
left out. runz records what it is given: put no secret and no private path in a run.

## The log

One JSON object per line, one line per run, oldest first. Lines are added and never changed.

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | number | the version of the line format, 1 |
| `time` | number | seconds since 1970, UTC |
| `tool` | text | what ran, such as `tot train` |
| `dataset` | text | the version id of the dataset |
| `recipe` | text | the recipe's name or id |
| `params` | object | parameters: numbers, texts, `true` or `false`; a whole number (64 bits, signed) has no decimal point and keeps every digit |
| `code` | object | `revision`, the commit, and `dirty`, whether it had changes on top |
| `seed` | number | the seed, a whole number |
| `metrics` | object | what was measured: finite numbers |
| `model` | text | the hash of the model |

A text is 1 to 1,024 bytes with no control character, a line at most 1 MiB and a log at most 256 MiB.
A field that isn't listed is an error, so any change to this table raises `format`. A line that can't
be read stops the reader, which names it: nothing is skipped quietly, and nothing is added to such a log.
The one exception is a torn last line, the start of a run that was stopped while it wrote: it is left
out, and the next run cuts it off.

## Fuzzing the reader

```bash
cd fuzz && cargo fuzz run log -- -max_total_time=60
```
