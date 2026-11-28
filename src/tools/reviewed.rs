//! Tool findings someone has looked at and judged fine, recorded in
//! `.workbench/reviewed.toml` so they stop being reported until the code they
//! were about changes. Measures aren't reviewed: a value that's fine calls for
//! a higher limit or an ignored path, which the config already has.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use toml::{Table, Value};

use super::embeddings::hash;

const FILE: &str = ".workbench/reviewed.toml";

const HEADER: &str = "\
# Tool findings someone has looked at and judged fine, committed so everyone
# shares them. `workbench review <id> --reason \"...\"` adds one. Each is left
# out of what workbench reports until the code it's about changes, and then
# it's reported again with its reason.
";

// Ids are only for typing, as reviews match on key and state, so a few
// characters are enough.
const ID_CHARS: usize = 4;
const STATE_CHARS: usize = 16;

/// What a finding is about, field by field, from paths and names only, so it
/// stays the same across workbench versions and grammar upgrades.
pub type Key = BTreeMap<String, Field>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    One(String),
    Many(Vec<String>),
}

/// How a tool's finding is matched with what's been reviewed.
#[derive(Clone, Default)]
pub struct Review {
    pub tool: &'static str,
    pub key: Key,
    /// A hash of what the reviewer looked at, so a review lapses when it
    /// changes.
    pub state: String,
    /// Says why it was reviewed, where it's being reported again anyway.
    pub previously: Option<String>,
}

impl Review {
    pub fn new(tool: &'static str, key: Vec<(&str, Field)>, looked_at: &str) -> Self {
        Review {
            tool,
            key: key
                .into_iter()
                .map(|(name, field)| (name.to_string(), field))
                .collect(),
            state: hash(looked_at)[..STATE_CHARS].to_string(),
            previously: None,
        }
    }

    pub fn id(&self) -> String {
        format!("{}-{}", self.tool, &hash(&key_lines(&self.key))[..ID_CHARS])
    }
}

/// The line saying a finding was reviewed, and why it's back.
fn previously(reason: &str, why_back: &str) -> String {
    format!("previously reviewed: {}, {why_back}", quoted(reason))
}

pub struct Record {
    pub tool: String,
    pub key: Key,
    pub state: String,
    pub reason: String,
}

impl Record {
    /// As it's written in the file, leaving out the state, which means nothing
    /// to a reader.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = vec![format!("tool = {}", quoted(&self.tool))];
        lines.extend(key_lines(&self.key).lines().map(String::from));
        lines.push(format!("reason = {}", quoted(&self.reason)));
        lines
    }
}

/// The repo's `.workbench/reviewed.toml`.
pub struct Reviewed {
    records: Vec<Record>,
}

impl Reviewed {
    pub fn load(root: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(root.join(FILE)) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err),
        };
        let table: Table = text.parse().map_err(in_file)?;
        let records = match table.get("reviewed") {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries.iter().map(record).collect::<Result<_, _>>()?,
            Some(_) => return Err(in_file("reviewed must be a list of [[reviewed]] entries")),
        };
        Ok(Reviewed { records })
    }

    /// The reason it was reviewed for, if it was and hasn't changed since.
    pub fn unchanged(&self, review: &Review) -> Option<&str> {
        self.matching(review)
            .into_iter()
            .find(|record| record.state == review.state)
            .map(|record| record.reason.as_str())
    }

    /// Whether to report the finding: not if it's been reviewed and hasn't
    /// changed since, unless the tool brings it `back`. One that has changed,
    /// or is back, is marked with why it was reviewed.
    pub fn keep(&self, review: &mut Review, back: Option<&str>) -> bool {
        if let Some(reason) = self.unchanged(review) {
            let Some(why_back) = back else {
                return false;
            };
            review.previously = Some(previously(reason, why_back));
            return true;
        }
        if let Some(record) = self.matching(review).last() {
            review.previously = Some(previously(&record.reason, "since changed"));
        }
        true
    }

    /// Records of the tools that ran that match none of their findings.
    /// One whose finding has changed isn't stale, as it's reported with it.
    pub fn stale(self, tools: &[&str], current: &[Review]) -> Vec<Record> {
        self.records
            .into_iter()
            .filter(|record| tools.contains(&record.tool.as_str()))
            .filter(|record| {
                !current
                    .iter()
                    .any(|review| review.tool == record.tool && review.key == record.key)
            })
            .collect()
    }

    fn matching(&self, review: &Review) -> Vec<&Record> {
        self.records
            .iter()
            .filter(|record| record.tool == review.tool && record.key == review.key)
            .collect()
    }

    /// Records `reviews`, findings about the same thing, as reviewed for
    /// `reason`, replacing any earlier review of it.
    fn add(mut self, root: &Path, reviews: &[&Review], reason: &str) -> io::Result<()> {
        self.records.retain(|record| {
            !reviews
                .iter()
                .any(|review| record.tool == review.tool && record.key == review.key)
        });
        self.records.extend(reviews.iter().map(|review| Record {
            tool: review.tool.to_string(),
            key: review.key.clone(),
            state: review.state.clone(),
            reason: reason.to_string(),
        }));
        let mut text = HEADER.to_string();
        for record in &self.records {
            let _ = write!(
                text,
                "\n[[reviewed]]\ntool = {}\n{}state = {}\nreason = {}\n",
                quoted(&record.tool),
                key_lines(&record.key),
                quoted(&record.state),
                quoted(&record.reason)
            );
        }
        let path = root.join(FILE);
        fs::create_dir_all(path.parent().expect("it's in .workbench/"))?;
        fs::write(path, text)
    }
}

/// `workbench review`: records the findings with `id` as reviewed, from those
/// each tool's own command finds. Findings about the same thing, like two
/// copied blocks in the same two functions, share an id and are reviewed
/// together.
pub fn review(root: &Path, id: &str, reason: &str) -> io::Result<String> {
    if reason.trim().is_empty() {
        return Err(io::Error::other("a review needs a --reason"));
    }
    let reviews = super::all(root, |_| Ok(true))?.reviews;
    let matches: Vec<&Review> = reviews.iter().filter(|r| r.id() == id).collect();
    let Some(first) = matches.first() else {
        return Err(io::Error::other(format!(
            "no finding has the id {id}; dupes, layout, coupling, check and validate print each one's"
        )));
    };
    if matches
        .iter()
        .any(|r| r.tool != first.tool || r.key != first.key)
    {
        return Err(io::Error::other(format!(
            "findings about different things share the id {id}, so it can't tell them apart"
        )));
    }
    Reviewed::load(root)?.add(root, &matches, reason)?;
    Ok(format!("Recorded {id} as reviewed in {FILE}."))
}

fn record(entry: &Value) -> io::Result<Record> {
    let Value::Table(entry) = entry else {
        return Err(in_file("each [[reviewed]] entry must be a table"));
    };
    let text = |name: &str| match entry.get(name) {
        Some(Value::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
        _ => Err(in_file(format!("each [[reviewed]] entry needs a {name}"))),
    };
    let (tool, state, reason) = (text("tool")?, text("state")?, text("reason")?);
    let mut key = Key::new();
    for (name, value) in entry {
        if ["tool", "state", "reason"].contains(&name.as_str()) {
            continue;
        }
        let field = match value {
            Value::String(text) => Field::One(text.clone()),
            Value::Array(items) => Field::Many(
                items
                    .iter()
                    .map(|item| item.as_str().map(String::from))
                    .collect::<Option<_>>()
                    .ok_or_else(|| in_file(format!("{name} must be a list of strings")))?,
            ),
            _ => {
                return Err(in_file(format!(
                    "{name} must be a string or a list of them"
                )))
            }
        };
        key.insert(name.clone(), field);
    }
    Ok(Record {
        tool,
        key,
        state,
        reason,
    })
}

fn key_lines(key: &Key) -> String {
    let mut text = String::new();
    for (name, field) in key {
        let value = match field {
            Field::One(one) => quoted(one),
            Field::Many(many) => {
                let quoted: Vec<String> = many.iter().map(|item| quoted(item)).collect();
                format!("[{}]", quoted.join(", "))
            }
        };
        let _ = writeln!(text, "{name} = {value}");
    }
    text
}

/// As a TOML basic string.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(quoted, "\\u{:04X}", c as u32);
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn in_file(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{FILE}: {err}"))
}
