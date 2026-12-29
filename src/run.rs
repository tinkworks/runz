//! One run: what a line of the log holds.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// The version of the line format that this build reads and writes.
pub const FORMAT: u32 = 1;

/// The longest name or text in a run, in bytes.
const MAX_TEXT: usize = 1024;

/// A training or eval run.
///
/// The log is meant to be shown and pasted: put no secret and no private path in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// The version of the format: [`FORMAT`].
    format: u32,
    /// When it ran, in seconds since 1970 (UTC).
    pub time: u64,
    /// What ran, such as `tot train`.
    pub tool: String,
    /// The version id of the dataset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset: Option<String>,
    /// The recipe's name or id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    /// The parameters it ran with.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Value>,
    /// The code it ran from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// The seed of its random numbers, if it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// What it measured. A number that is not finite is refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metrics: BTreeMap<String, f64>,
    /// The hash of the model it wrote or measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// A parameter's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    /// A whole number, written with no decimal point, so that every digit is kept.
    Integer(i64),
    Number(f64),
    Text(String),
}

/// The code a run was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    /// The commit.
    pub revision: String,
    /// Whether the code had changes that are not in the commit; `None` if that is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
}

/// Why a run can't be in a log. Names the field, never its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// The format is not [`FORMAT`].
    Format(u32),
    /// A name or text is empty, longer than 1,024 bytes, or has a control character.
    Text(&'static str),
    /// A number is not finite, which JSON can't hold.
    NotFinite(&'static str),
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(found) => write!(f, "format {found}, and this build reads {FORMAT}"),
            Self::Text(field) => write!(f, "{field}: must be 1 to {MAX_TEXT} bytes with no control character"),
            Self::NotFinite(field) => write!(f, "{field}: must be a finite number"),
        }
    }
}

impl std::error::Error for Invalid {}

impl Run {
    /// A run of `tool` at `time`, in seconds since 1970, with nothing else known.
    pub fn new(tool: impl Into<String>, time: u64) -> Self {
        Self {
            format: FORMAT,
            time,
            tool: tool.into(),
            dataset: None,
            recipe: None,
            params: BTreeMap::new(),
            code: None,
            seed: None,
            metrics: BTreeMap::new(),
            model: None,
        }
    }

    /// Checks what the types don't: the version, the texts and the numbers.
    pub fn check(&self) -> Result<(), Invalid> {
        if self.format != FORMAT {
            return Err(Invalid::Format(self.format));
        }
        text("tool", Some(&self.tool))?;
        text("dataset", self.dataset.as_deref())?;
        text("recipe", self.recipe.as_deref())?;
        text("model", self.model.as_deref())?;
        text("code", self.code.as_ref().map(|code| code.revision.as_str()))?;
        for (name, value) in &self.params {
            text("params", Some(name))?;
            match value {
                Value::Text(value) => text("params", Some(value))?,
                Value::Number(value) if !value.is_finite() => return Err(Invalid::NotFinite("params")),
                Value::Number(_) | Value::Integer(_) | Value::Bool(_) => {}
            }
        }
        for (name, value) in &self.metrics {
            text("metrics", Some(name))?;
            if !value.is_finite() {
                return Err(Invalid::NotFinite("metrics"));
            }
        }
        Ok(())
    }
}

fn text(field: &'static str, value: Option<&str>) -> Result<(), Invalid> {
    match value {
        Some(value) if value.is_empty() || value.len() > MAX_TEXT || value.chars().any(char::is_control) => Err(Invalid::Text(field)),
        _ => Ok(()),
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => value.fmt(f),
            Self::Integer(value) => value.fmt(f),
            Self::Number(value) => value.fmt(f),
            Self::Text(value) => f.write_str(value),
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.revision)?;
        f.write_str(match self.dirty {
            Some(true) => " (changed)",
            Some(false) => "",
            None => " (changed or not: unknown)",
        })
    }
}
