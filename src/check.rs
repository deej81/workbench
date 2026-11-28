use std::collections::HashMap;
use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::config::{self, Measure};
use crate::files;
use crate::git::{self, Blobs};
use crate::language;
use crate::measures::{by_name, Engine, Health, Values};
use crate::tools::coupling;
use crate::tools::dupes::{self, Location};
use crate::tools::layout;
use crate::tools::reviewed::{Record, Review, Reviewed};

mod diff;
mod print;

use diff::{changed_lines, commit, renamed};
pub use print::{print, print_validate};

/// What `check` or `validate` found: the measures' findings, those of each
/// tool the config runs in them, and reviews of those tools' findings that
/// no longer match any.
pub struct Found {
    pub health: Vec<FileHealth>,
    pub dupes: Vec<Dupe>,
    pub layout: Vec<layout::Group>,
    pub coupling: Vec<coupling::Pair>,
    pub stale: Vec<Record>,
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
        self.count(Level::Warn) + self.dupes.len() + layout + self.coupling.len() + self.stale.len()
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
    let reviewed = Reviewed::load(root)?;
    Ok(Found {
        health: health(root, base)?,
        dupes: if config::in_check(root, "dupes")? {
            introduced_dupes(root, base, &reviewed)?
        } else {
            Vec::new()
        },
        layout: if config::in_check(root, "layout")? {
            introduced_layout(root, base, &reviewed)?
        } else {
            Vec::new()
        },
        coupling: if config::in_check(root, "coupling")? {
            introduced_coupling(root, base, &reviewed)?
        } else {
            Vec::new()
        },
        stale: Vec::new(),
    })
}

/// Everything at `lowest` or above in the working tree, however it got there.
/// Tools only warn, so they're left out unless `lowest` is `Warn`.
pub fn current(root: &Path, lowest: Level) -> io::Result<Found> {
    let mut found = Found {
        health: over_limits(root, lowest)?,
        dupes: Vec::new(),
        layout: Vec::new(),
        coupling: Vec::new(),
        stale: Vec::new(),
    };
    if lowest == Level::Warn {
        current_tools(root, &mut found)?;
    }
    Ok(found)
}

/// The findings of each tool the config runs, and the reviews of their
/// findings that match none now.
fn current_tools(root: &Path, found: &mut Found) -> io::Result<()> {
    let reviewed = Reviewed::load(root)?;
    let mut ran = Vec::new();
    let mut reviews = Vec::new();
    if config::in_check(root, "dupes")? {
        let mut dupes = dupes::find(root)?;
        reviews.extend(dupes.reviews().cloned());
        ran.push("dupes");
        // Check and validate don't list them, so they needn't be looked up.
        dupes.namesakes.clear();
        dupes.drop_reviewed(root, &reviewed)?;
        found.dupes = dupes
            .groups
            .into_iter()
            .map(|group| Dupe {
                new: Vec::new(),
                existing: group.copies,
                differences: group.differences,
                review: group.review,
            })
            .collect();
    }
    if config::in_check(root, "layout")? {
        let mut groups = layout::find(root)?;
        reviews.extend(layout::reviews(&groups).cloned());
        ran.push("layout");
        layout::drop_reviewed(&mut groups, &reviewed);
        groups.retain(layout::Group::has_findings);
        found.layout = groups;
    }
    if config::in_check(root, "coupling")? {
        let mut pairs = coupling::find(root)?;
        reviews.extend(coupling::reviews(&pairs).cloned());
        ran.push("coupling");
        coupling::drop_reviewed(&mut pairs, &reviewed);
        found.coupling = pairs;
    }
    found.stale = reviewed.stale(&ran, &reviews);
    Ok(())
}

/// A group of duplicated code that the changes added to.
pub struct Dupe {
    /// Copies on changed lines, empty where nothing changed.
    pub new: Vec<Location>,
    pub existing: Vec<Location>,
    pub differences: Vec<Vec<String>>,
    pub review: Review,
}

/// Layout findings in the working tree that weren't at `base`: a sibling newly
/// missing a role, or a kind of file newly kept somewhere different.
fn introduced_layout(
    root: &Path,
    base: &str,
    reviewed: &Reviewed,
) -> io::Result<Vec<layout::Group>> {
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
    layout::drop_reviewed(&mut groups, reviewed);
    groups.retain(layout::Group::has_findings);
    Ok(groups)
}

/// Coupling of the files the changes since `base` touch, from committed history,
/// which uncommitted changes can't add to: what's worth knowing while changing
/// a file is that it keeps changing with another elsewhere.
fn introduced_coupling(
    root: &Path,
    base: &str,
    reviewed: &Reviewed,
) -> io::Result<Vec<coupling::Pair>> {
    let changed = changed_lines(root, &commit(root, base)?)?;
    let mut pairs = coupling::find(root)?;
    pairs.retain(|pair| pair.paths.iter().any(|path| changed.contains_key(path)));
    coupling::drop_reviewed(&mut pairs, reviewed);
    Ok(pairs)
}

/// Duplicated code in the working tree that the changes since `base` added to.
fn introduced_dupes(root: &Path, base: &str, reviewed: &Reviewed) -> io::Result<Vec<Dupe>> {
    let base = commit(root, base)?;
    let base = base.as_str();

    let changed = changed_lines(root, base)?;
    let at_base = dupes::copies_by_fingerprint(base_files(root, base)?.into_iter());
    let groups = dupes::find(root)?.groups.into_iter().filter(|group| {
        group.copies.len() > at_base.get(&group.fingerprint).copied().unwrap_or(0)
            && group.copies.iter().any(|copy| touches(&changed, copy))
    });
    let mut found = dupes::Found {
        groups: groups.collect(),
        namesakes: Vec::new(),
    };
    found.drop_reviewed(root, reviewed)?;
    Ok(found
        .groups
        .into_iter()
        .map(|group| {
            let (new, existing) = group
                .copies
                .into_iter()
                .partition(|copy| touches(&changed, copy));
            Dupe {
                new,
                existing,
                differences: group.differences,
                review: group.review,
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
    let at_base: HashMap<PathBuf, String> = git::tree_files(root, &ignored, &base)?
        .into_iter()
        .collect();
    let renamed = renamed(root, &base)?;
    let engine = Engine::open(root)?;
    let mut blobs = Blobs::open(root)?;
    let mut paths: Vec<&PathBuf> = changed.keys().collect();
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        if git::is_hidden(path) || ignored.matched(path, false).is_ignore() {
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

/// Contents of the files at `base` that duplicate detection can parse, read from
/// git so the working tree and index are left alone.
fn base_files(root: &Path, base: &str) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut blobs = Blobs::open(root)?;
    git::tree_files(root, &files::ignored(root, files::Check::Dupes)?, base)?
        .into_iter()
        .filter(|(path, _)| {
            language::for_path(path).is_some_and(|lang| lang.grammar(path).is_some())
        })
        .map(|(path, blob)| Ok((path, blobs.read(&blob)?)))
        .collect()
}
