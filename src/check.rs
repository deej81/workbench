use std::collections::HashMap;
use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::config::{self, Measure};
use crate::dupes::{self, Location};
use crate::files;
use crate::health::{by_name, Engine, Health, Values};
use crate::history::{self, Blobs};
use crate::language;
use crate::layout;

mod print;

pub use print::{print, print_validate};

/// What `check` or `validate` found: the measures' findings, and those of each
/// tool the config runs in them.
pub struct Found {
    pub health: Vec<FileHealth>,
    pub dupes: Vec<Dupe>,
    pub layout: Vec<layout::Group>,
}

impl Found {
    pub fn failures(&self) -> usize {
        self.count(Level::Fail)
    }

    /// Each tool finding is one, as tools only ever warn.
    pub fn warnings(&self) -> usize {
        let layout: usize = self
            .layout
            .iter()
            .map(|group| group.gaps.len() + group.scattered.len())
            .sum();
        self.count(Level::Warn) + self.dupes.len() + layout
    }

    fn count(&self, level: Level) -> usize {
        self.health
            .iter()
            .flat_map(|file| &file.findings)
            .filter(|finding| finding.level == level)
            .count()
    }
}

/// What the changes since `base` introduced.
pub fn introduced(root: &Path, base: &str) -> io::Result<Found> {
    Ok(Found {
        health: health(root, base)?,
        dupes: if config::in_check(root, "dupes")? {
            introduced_dupes(root, base)?
        } else {
            Vec::new()
        },
        layout: if config::in_check(root, "layout")? {
            introduced_layout(root, base)?
        } else {
            Vec::new()
        },
    })
}

/// Everything at `lowest` or above in the working tree, however it got there.
/// Tools only warn, so they're left out unless `lowest` is `Warn`.
pub fn current(root: &Path, lowest: Level) -> io::Result<Found> {
    let tools = lowest == Level::Warn;
    let dupes = if tools && config::in_check(root, "dupes")? {
        dupes::find(root)?
            .groups
            .into_iter()
            .map(|group| Dupe {
                new: Vec::new(),
                existing: group.copies,
                differences: group.differences,
            })
            .collect()
    } else {
        Vec::new()
    };
    let layout = if tools && config::in_check(root, "layout")? {
        let mut groups = layout::find(root)?;
        groups.retain(layout::Group::has_findings);
        groups
    } else {
        Vec::new()
    };
    Ok(Found {
        health: over_limits(root, lowest)?,
        dupes,
        layout,
    })
}

/// A group of duplicated code that the changes added to.
pub struct Dupe {
    /// Copies on changed lines, empty where nothing changed.
    pub new: Vec<Location>,
    pub existing: Vec<Location>,
    pub differences: Vec<Vec<String>>,
}

/// Layout findings in the working tree that weren't at `base`: a sibling newly
/// missing a role, or a kind of file newly kept somewhere different.
fn introduced_layout(root: &Path, base: &str) -> io::Result<Vec<layout::Group>> {
    let before = layout::find_at(root, &commit(root, base)?)?;
    let was_missing = |role: &str, sibling: &String| {
        before
            .iter()
            .flat_map(|group| &group.gaps)
            .any(|gap| gap.role == role && gap.missing.contains(sibling))
    };
    let was_placed = |kind: &str, place: &(String, Vec<String>)| {
        before
            .iter()
            .flat_map(|group| &group.scattered)
            .filter(|scattered| scattered.kind == kind)
            .any(|scattered| scattered.places.contains(place))
    };
    let mut groups = layout::find(root)?;
    for group in &mut groups {
        group.gaps.retain(|gap| {
            gap.missing
                .iter()
                .any(|sibling| !was_missing(&gap.role, sibling))
        });
        group.scattered.retain(|scattered| {
            scattered
                .places
                .iter()
                .any(|place| !was_placed(&scattered.kind, place))
        });
    }
    groups.retain(layout::Group::has_findings);
    Ok(groups)
}

/// Duplicated code in the working tree that the changes since `base` added to.
fn introduced_dupes(root: &Path, base: &str) -> io::Result<Vec<Dupe>> {
    let base = commit(root, base)?;
    let base = base.as_str();

    let changed = changed_lines(root, base)?;
    let at_base = dupes::copies_by_fingerprint(base_files(root, base)?.into_iter());
    Ok(dupes::find(root)?
        .groups
        .into_iter()
        .filter(|group| {
            group.copies.len() > at_base.get(&group.fingerprint).copied().unwrap_or(0)
                && group.copies.iter().any(|copy| touches(&changed, copy))
        })
        .map(|group| {
            let (new, existing) = group
                .copies
                .into_iter()
                .partition(|copy| touches(&changed, copy));
            Dupe {
                new,
                existing,
                differences: group.differences,
            }
        })
        .collect())
}

fn touches(changed: &HashMap<PathBuf, Vec<RangeInclusive<usize>>>, copy: &Location) -> bool {
    changed.get(&copy.path).is_some_and(|ranges| {
        ranges
            .iter()
            .any(|r| r.start() <= copy.lines.end() && copy.lines.start() <= r.end())
    })
}

/// A changed file with values the changes took over a level, or made worse
/// where they already were.
pub struct FileHealth {
    pub path: PathBuf,
    /// `None` for a file that's new since the base.
    pub before: Option<f64>,
    pub after: f64,
    pub findings: Vec<Finding>,
}

pub struct Finding {
    pub name: String,
    pub measure: Measure,
    pub level: Level,
    /// The function it's in, as its name and lines, or `None` for the file.
    pub function: Option<(Option<String>, RangeInclusive<usize>)>,
    pub value: usize,
    /// `None` where it's new since the base.
    pub was: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Warn,
    Fail,
}

impl Level {
    fn of(value: usize, measure: &Measure) -> Option<Level> {
        if value > measure.fail {
            Some(Level::Fail)
        } else if value > measure.warn {
            Some(Level::Warn)
        } else {
            None
        }
    }
}

/// Changed files whose measures the changes since `base` took over a level,
/// or made worse where they already were. Code over a level that the changes
/// didn't touch isn't reported. A plugin measure's error is returned, rather
/// than left out as the report does, so a check never passes without it.
fn health(root: &Path, base: &str) -> io::Result<Vec<FileHealth>> {
    let base = commit(root, base)?;
    let changed = changed_lines(root, &base)?;
    let ignored = files::ignored(root, files::Check::Measures)?;
    let at_base: HashMap<PathBuf, String> = history::tree_files(root, &ignored, &base)?
        .into_iter()
        .collect();
    let renamed = renamed(root, &base)?;
    let engine = Engine::open(root)?;
    let mut blobs = Blobs::open(root)?;
    let mut paths: Vec<&PathBuf> = changed.keys().collect();
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        if history::is_hidden(path) || ignored.matched(path, false).is_ignore() {
            continue;
        }
        let was_at = renamed.get(path).unwrap_or(path);
        let before = match at_base.get(was_at) {
            Some(blob) => Some(blobs.read(blob)?),
            None => None,
        };
        found.extend(file_health(root, &engine, path, before, &changed[path])?);
    }
    Ok(found)
}

/// Every file in the working tree with values at `lowest` or above, keeping
/// only those findings.
fn over_limits(root: &Path, lowest: Level) -> io::Result<Vec<FileHealth>> {
    let engine = Engine::open(root)?;
    let whole_file = 1..=usize::MAX;
    let mut paths: Vec<PathBuf> = files::walk(root, files::Check::Measures)?.collect();
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        let Some(mut file) = file_health(
            root,
            &engine,
            &path,
            None,
            std::slice::from_ref(&whole_file),
        )?
        else {
            continue;
        };
        file.findings.retain(|finding| finding.level >= lowest);
        if !file.findings.is_empty() {
            found.push(file);
        }
    }
    Ok(found)
}

/// `before` is the file's contents at the base, if it was there.
fn file_health(
    root: &Path,
    engine: &Engine,
    path: &Path,
    before: Option<Vec<u8>>,
    changed: &[RangeInclusive<usize>],
) -> io::Result<Option<FileHealth>> {
    // Deleted files have nothing left to measure.
    let Ok(bytes) = fs::read(root.join(path)) else {
        return Ok(None);
    };
    let Some((_, after)) = engine.measure_file(path, &bytes) else {
        return Ok(None);
    };
    let before = before.and_then(|bytes| Some(engine.measure_file(path, &bytes)?.1));
    for health in before.iter().chain([&after]) {
        if let Some(error) = health.errors.first() {
            return Err(io::Error::other(error.message.clone()));
        }
    }
    let findings = findings(engine, before.as_ref(), &after, changed);
    Ok((!findings.is_empty()).then(|| FileHealth {
        path: path.to_path_buf(),
        before: before.and_then(|health| health.score),
        after: after.score.expect("unscored only with errors"),
        findings,
    }))
}

fn findings(
    engine: &Engine,
    before: Option<&Health>,
    after: &Health,
    changed: &[RangeInclusive<usize>],
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for reading in &after.readings {
        let Some(measure) = engine.measure(&reading.measure) else {
            continue;
        };
        let was = before
            .and_then(|health| {
                health
                    .readings
                    .iter()
                    .find(|r| r.measure == reading.measure)
            })
            .map(|reading| &reading.values);
        for (function, value, was) in compared(&reading.values, was, changed) {
            let Some(level) = Level::of(value, measure) else {
                continue;
            };
            let worse = was.is_none_or(|was| Level::of(was, measure) < Some(level) || value > was);
            if worse {
                findings.push(Finding {
                    name: reading.measure.to_string(),
                    measure: measure.clone(),
                    level,
                    function,
                    value,
                    was,
                });
            }
        }
    }
    findings.sort_by_key(|f| f.function.as_ref().map(|(_, lines)| *lines.start()));
    findings
}

type Compared = (
    Option<(Option<String>, RangeInclusive<usize>)>,
    usize,
    Option<usize>,
);

/// Each value now, where it is and what it was at the base. Functions the
/// changes didn't touch are left out.
fn compared(
    values: &Values,
    was: Option<&Values>,
    changed: &[RangeInclusive<usize>],
) -> Vec<Compared> {
    match values {
        Values::File(value) => {
            let was = match was {
                Some(Values::File(was)) => Some(*was),
                _ => None,
            };
            vec![(None, *value, was)]
        }
        Values::Functions(functions) => {
            let was = match was {
                Some(Values::Functions(was)) => by_name(was),
                _ => HashMap::new(),
            };
            by_name(functions)
                .into_iter()
                .filter(|(_, function)| {
                    changed.iter().any(|r| {
                        r.start() <= function.lines.end() && function.lines.start() <= r.end()
                    })
                })
                .map(|(key, function)| {
                    let at = (function.name.clone(), function.lines.clone());
                    (Some(at), function.value, was.get(&key).map(|f| f.value))
                })
                .collect()
        }
    }
}

/// `base` as a commit id, or an error saying it isn't one.
fn commit(root: &Path, base: &str) -> io::Result<String> {
    let id = history::git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base}^{{commit}}"),
        ],
    )
    .map_err(|_| io::Error::other(format!("{base} is not a commit")))?;
    Ok(id.trim().to_string())
}

/// The path each file renamed since `base` had there, by its path now, so a
/// moved file is compared with what it was rather than taken for new.
fn renamed(root: &Path, base: &str) -> io::Result<HashMap<PathBuf, PathBuf>> {
    let diff = history::git(root, &["diff", "-M", "--name-status", "-z", base, "--"])?;
    let mut fields = diff.split_terminator('\0');
    let mut renamed = HashMap::new();
    while let Some(status) = fields.next() {
        // Renames and copies list two paths, every other change one.
        if status.starts_with('R') || status.starts_with('C') {
            let (Some(from), Some(to)) = (fields.next(), fields.next()) else {
                break;
            };
            if status.starts_with('R') {
                renamed.insert(PathBuf::from(to), PathBuf::from(from));
            }
        } else {
            fields.next();
        }
    }
    Ok(renamed)
}
/// Lines in the working tree that differ from `base`, by file. Every line of an
/// untracked file counts.
fn changed_lines(
    root: &Path,
    base: &str,
) -> io::Result<HashMap<PathBuf, Vec<RangeInclusive<usize>>>> {
    let mut changed: HashMap<PathBuf, Vec<RangeInclusive<usize>>> = HashMap::new();
    // Explicit prefixes and no external tools, so user config can't change the format.
    let diff = history::git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "-U0",
            "-M",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base,
            "--",
        ],
    )?;
    let mut path = None;
    // Only between `diff --git` and the first hunk, because an added line can
    // also start with `+++ `.
    let mut in_header = false;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            in_header = true;
            path = None;
        } else if let (Some(header), true) = (line.strip_prefix("+++ "), in_header) {
            path = header
                .strip_prefix("b/")
                .map(|p| PathBuf::from(p.trim_end_matches('\t')));
        } else if let (Some(hunk), Some(path)) = (line.strip_prefix("@@ "), &path) {
            in_header = false;
            let Some(range) = hunk_lines(hunk) else {
                continue;
            };
            changed.entry(path.clone()).or_default().push(range);
        }
    }

    changed.extend(untracked(root)?);
    Ok(changed)
}

/// Untracked files, each changed throughout.
fn untracked(root: &Path) -> io::Result<Vec<(PathBuf, Vec<RangeInclusive<usize>>)>> {
    let untracked = history::git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let whole_file = 1..=usize::MAX;
    Ok(untracked
        .split_terminator('\0')
        .map(|path| (PathBuf::from(path), vec![whole_file.clone()]))
        .collect())
}

/// The new-side lines of a hunk header such as `-10,2 +12,3 @@`.
fn hunk_lines(hunk: &str) -> Option<RangeInclusive<usize>> {
    let new = hunk.split(' ').find_map(|field| field.strip_prefix('+'))?;
    let (start, count) = match new.split_once(',') {
        Some((start, count)) => (start.parse::<usize>().ok()?, count.parse::<usize>().ok()?),
        None => (new.parse().ok()?, 1),
    };
    // A pure deletion sits between `start` and the line after it. Removing lines
    // can make code match other code, so both neighbours count as changed.
    Some(if count == 0 {
        start..=start + 1
    } else {
        start..=start + count - 1
    })
}

/// Contents of the files at `base` that duplicate detection can parse, read from
/// git so the working tree and index are left alone.
fn base_files(root: &Path, base: &str) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut blobs = Blobs::open(root)?;
    history::tree_files(root, &files::ignored(root, files::Check::Dupes)?, base)?
        .into_iter()
        .filter(|(path, _)| {
            language::for_path(path).is_some_and(|lang| lang.grammar(path).is_some())
        })
        .map(|(path, blob)| Ok((path, blobs.read(&blob)?)))
        .collect()
}
