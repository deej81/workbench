//! Change coupling: files that keep changing together though they live in
//! different directories, a sign one concept is spread across places. Counted
//! over the commits in the hotspot window, from git history alone.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use crate::config;
use crate::files::{self, Check};
use crate::git;
use crate::tools::reviewed::Review;

mod reviewed;

pub use reviewed::{drop_reviewed, reviews};

/// Fewer commits than this together is a coincidence, like two files both
/// touched by a couple of unrelated fixes in one week.
pub const MIN_SHARED_COMMITS: usize = 5;
/// Of the commits changing the less-changed file, the share that changed the
/// other too, as a percentage. Below half, the files mostly change apart.
pub const MIN_COUPLING_PERCENT: usize = 50;
/// A commit changing more files than this is a sweep, like a reformat, a rename
/// across the code or a move of whole directories, whose files changed together
/// because of the sweep rather than because they hold one concept.
const MAX_FILES_PER_COMMIT: usize = 20;

/// Two files in different directories that keep changing together.
pub struct Pair {
    /// Sorted.
    pub paths: [PathBuf; 2],
    /// Commits in the window changing each of `paths`.
    pub changes: [usize; 2],
    /// Commits in the window changing both.
    pub shared: usize,
    pub review: Review,
}

impl Pair {
    /// Shared commits as a percentage of the less-changed file's, so a file
    /// that changes with everything doesn't dilute a small one that only ever
    /// changes with it.
    pub fn percent(&self) -> usize {
        self.shared * 100 / self.changes[0].min(self.changes[1])
    }
}

pub fn find(root: &Path) -> io::Result<Vec<Pair>> {
    // Deleted and renamed-away paths can't be moved together any more.
    let current: HashSet<PathBuf> = files::walk(root, Check::Coupling)?.collect();
    let window_days = config::hotspots(root)?.window_days;
    let commits = changed_files(root, window_days)?
        .into_iter()
        .map(|files| files.into_iter().filter(|f| current.contains(f)).collect())
        .collect::<Vec<BTreeSet<PathBuf>>>();
    Ok(pairs(&commits))
}

/// The files each first-parent commit in the window changed.
/// The window ends at HEAD's commit rather than now, as the report's does.
fn changed_files(root: &Path, window_days: usize) -> io::Result<Vec<Vec<PathBuf>>> {
    if git::git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err() {
        return Ok(Vec::new());
    }
    // Renames are left as a deletion and an addition, as only the path now
    // matters, and a merge counts as what it brought in.
    let log = git::git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "--no-renames",
            "--name-only",
            "--format=%x00%ct",
            "HEAD",
        ],
    )?;
    let commits: Vec<(i64, Vec<PathBuf>)> = log
        .split('\0')
        .skip(1)
        .filter_map(|entry| {
            let mut lines = entry.lines();
            let time = lines.next()?.parse().ok()?;
            let files = lines.filter(|l| !l.is_empty()).map(PathBuf::from);
            Some((time, files.collect()))
        })
        .collect();
    // Rebases and cherry-picks can leave commit dates out of order.
    let head_time = commits.iter().map(|(time, _)| *time).max().unwrap_or(0);
    let start = head_time - window_days as i64 * 24 * 60 * 60;
    Ok(commits
        .into_iter()
        .filter(|(time, _)| *time >= start)
        .map(|(_, files)| files)
        .collect())
}

/// Pairs of files in different directories coupled enough to report, most
/// coupled first.
pub fn pairs(commits: &[BTreeSet<PathBuf>]) -> Vec<Pair> {
    let mut changes: HashMap<&PathBuf, usize> = HashMap::new();
    let mut shared: HashMap<(&PathBuf, &PathBuf), usize> = HashMap::new();
    for files in commits.iter().filter(|f| f.len() <= MAX_FILES_PER_COMMIT) {
        for (i, a) in files.iter().enumerate() {
            *changes.entry(a).or_default() += 1;
            for b in files.iter().skip(i + 1) {
                *shared.entry((a, b)).or_default() += 1;
            }
        }
    }
    let mut pairs: Vec<Pair> = shared
        .into_iter()
        .filter(|&((a, b), both)| both >= MIN_SHARED_COMMITS && !together(a, b))
        .map(|((a, b), both)| Pair {
            paths: [a.clone(), b.clone()],
            changes: [changes[a], changes[b]],
            shared: both,
            review: Review::default(),
        })
        .filter(|pair| pair.percent() >= MIN_COUPLING_PERCENT)
        .collect();
    pairs.iter_mut().for_each(reviewed::add_review);
    pairs.sort_by(|a, b| {
        (b.percent(), b.shared)
            .cmp(&(a.percent(), a.shared))
            .then_with(|| a.paths.cmp(&b.paths))
    });
    pairs
}

/// Whether `a` and `b` live in one place: one directory, or a file and the
/// directory named after it, like Rust's `check.rs` and `check/` or Elixir's
/// `accounts.ex` and `accounts/`, which hold one module between them.
fn together(a: &Path, b: &Path) -> bool {
    let owns = |file: &Path, other: &Path| {
        other
            .parent()
            .is_some_and(|dir| dir.starts_with(file.with_extension("")))
    };
    a.parent() == b.parent() || owns(a, b) || owns(b, a)
}

#[cfg(test)]
mod tests;
