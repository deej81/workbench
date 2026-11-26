use std::collections::HashMap;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::dupes::{self, Location};
use crate::files;
use crate::history::{self, Blobs};
use crate::language;

/// A group of duplicated code that the changes added to.
pub struct Dupe {
    /// Copies on changed lines.
    pub new: Vec<Location>,
    pub existing: Vec<Location>,
    pub differences: Vec<Vec<String>>,
}

/// Duplicated code in the working tree that the changes since `base` added to.
pub fn introduced_dupes(root: &Path, base: &str) -> io::Result<Vec<Dupe>> {
    let base = history::git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base}^{{commit}}"),
        ],
    )
    .map_err(|_| io::Error::other(format!("{base} is not a commit")))?;
    let base = base.trim();

    let changed = changed_lines(root, base)?;
    let at_base = dupes::copies_by_fingerprint(base_files(root, base)?.into_iter());
    Ok(dupes::find(root)?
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

    let untracked = history::git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    for path in untracked.split_terminator('\0') {
        let whole_file = 1..=usize::MAX;
        changed.insert(PathBuf::from(path), vec![whole_file]);
    }
    Ok(changed)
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
