// How the working tree differs from a base commit, as git reports it.

use std::collections::HashMap;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::history;

/// `base` as a commit id, or an error saying it isn't one.
pub(super) fn commit(root: &Path, base: &str) -> io::Result<String> {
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
pub(super) fn renamed(root: &Path, base: &str) -> io::Result<HashMap<PathBuf, PathBuf>> {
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
pub(super) fn changed_lines(
    root: &Path,
    base: &str,
) -> io::Result<HashMap<PathBuf, Vec<RangeInclusive<usize>>>> {
    let mut changed = hunks(&diff(root, base)?);
    changed.extend(untracked(root)?);
    Ok(changed)
}

/// The diff from `base` with no context lines, so each hunk is only what changed.
fn diff(root: &Path, base: &str) -> io::Result<String> {
    // Explicit prefixes and no external tools, so user config can't change the format.
    history::git(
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
    )
}

/// The new-side lines of each hunk in `diff`, by file.
fn hunks(diff: &str) -> HashMap<PathBuf, Vec<RangeInclusive<usize>>> {
    let mut changed: HashMap<PathBuf, Vec<RangeInclusive<usize>>> = HashMap::new();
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
    changed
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
