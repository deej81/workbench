//! Change coupling: files that keep changing together though they live in
//! different directories, a sign one concept is spread across places. Counted
//! over the commits in the hotspot window, from git history alone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
/// The fewest commits a file must share with another to count towards a group
/// of its directory's files coupled with that one. A couple of commits
/// together is a coincidence even when it's half the file's, and would pad a
/// group or make one of what's only a pair.
const MIN_SIBLING_SHARED_COMMITS: usize = 3;
/// A commit changing more files than this is a sweep, like a reformat, a rename
/// across the code or a move of whole directories, whose files changed together
/// because of the sweep rather than because they hold one concept.
const MAX_FILES_PER_COMMIT: usize = 20;

/// Two places apart that keep changing together: two files, or a file and two
/// or more files of a directory, taken as a whole.
pub struct Pair {
    /// Two files, sorted, or a file and a directory, ending in `/`.
    pub paths: [PathBuf; 2],
    /// Commits in the window changing each of `paths`, for a directory any of
    /// `siblings`.
    pub changes: [usize; 2],
    /// Commits in the window changing both.
    pub shared: usize,
    /// For a directory, its files coupled with the file, each with its commits
    /// shared with the file, most first. Empty for two files.
    pub siblings: Vec<(PathBuf, usize)>,
    pub review: Review,
}

impl Pair {
    /// Shared commits as a percentage of the less-changed side's, so a file
    /// that changes with everything doesn't dilute a small one that only ever
    /// changes with it.
    pub fn percent(&self) -> usize {
        self.shared * 100 / self.changes[0].min(self.changes[1])
    }

    /// The files it's about.
    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        let paths = if self.siblings.is_empty() { 2 } else { 1 };
        let siblings = self.siblings.iter().map(|(path, _)| path);
        self.paths.iter().take(paths).chain(siblings)
    }

    /// `siblings` as shown after the directory's commits, each by its file
    /// name, which `show` can link to the file.
    pub fn siblings_shown(&self, show: impl Fn(&Path, &str) -> String) -> String {
        let shown: Vec<String> = self
            .siblings
            .iter()
            .map(|(path, shared)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{} {shared}", show(path, &name))
            })
            .collect();
        match shown.is_empty() {
            true => String::new(),
            false => format!("; {}", shown.join(", ")),
        }
    }

    /// Whether `pair`, of two files, is the file with one of these siblings,
    /// so reporting both would report the same coupling twice.
    fn holds(&self, pair: &Pair) -> bool {
        let [a, b] = &pair.paths;
        let sibling = |path: &PathBuf| self.siblings.iter().any(|(s, _)| s == path);
        (self.paths[0] == *a && sibling(b)) || (self.paths[0] == *b && sibling(a))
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

/// Pairs of places apart coupled enough to report, most coupled first. Files
/// each coupled with one file, though in too few commits to report, can add up:
/// two or more in one directory are reported with it as a whole, which takes in
/// their pairs with the file, so a file changing with a set of siblings shows
/// as one finding rather than several or none.
pub fn pairs(commits: &[BTreeSet<PathBuf>]) -> Vec<Pair> {
    let commits: Vec<&BTreeSet<PathBuf>> = commits
        .iter()
        .filter(|files| files.len() <= MAX_FILES_PER_COMMIT)
        .collect();
    let mut changes: HashMap<&PathBuf, usize> = HashMap::new();
    for file in commits.iter().copied().flatten() {
        *changes.entry(file).or_default() += 1;
    }
    let coupled = coupled(&commits, &changes);
    let mut pairs = groups(&commits, &changes, &coupled);
    let files: Vec<Pair> = coupled
        .into_iter()
        .filter(|pair| pair.shared >= MIN_SHARED_COMMITS)
        .filter(|pair| !pairs.iter().any(|group| group.holds(pair)))
        .collect();
    pairs.extend(files);
    pairs.iter_mut().for_each(reviewed::add_review);
    pairs.sort_by(|a, b| {
        (b.percent(), b.shared)
            .cmp(&(a.percent(), a.shared))
            .then_with(|| a.paths.cmp(&b.paths))
    });
    pairs
}

/// Pairs of files apart coupled enough, however few commits they share.
fn coupled(commits: &[&BTreeSet<PathBuf>], changes: &HashMap<&PathBuf, usize>) -> Vec<Pair> {
    let mut shared: HashMap<(&PathBuf, &PathBuf), usize> = HashMap::new();
    for files in commits {
        for (i, a) in files.iter().enumerate() {
            for b in files.iter().skip(i + 1) {
                *shared.entry((a, b)).or_default() += 1;
            }
        }
    }
    shared
        .into_iter()
        .filter(|&((a, b), _)| !together(a, b))
        .map(|((a, b), both)| Pair {
            paths: [a.clone(), b.clone()],
            changes: [changes[a], changes[b]],
            shared: both,
            siblings: Vec::new(),
            review: Review::default(),
        })
        .filter(|pair| pair.percent() >= MIN_COUPLING_PERCENT)
        .collect()
}

/// Files coupled with two or more files of one directory, from `coupled`,
/// with those files as a whole.
fn groups(
    commits: &[&BTreeSet<PathBuf>],
    changes: &HashMap<&PathBuf, usize>,
    coupled: &[Pair],
) -> Vec<Pair> {
    let mut siblings: BTreeMap<(&PathBuf, &Path), BTreeSet<&PathBuf>> = BTreeMap::new();
    for pair in coupled
        .iter()
        .filter(|pair| pair.shared >= MIN_SIBLING_SHARED_COMMITS)
    {
        let [a, b] = &pair.paths;
        for (file, other) in [(a, b), (b, a)] {
            if let Some(dir) = other.parent() {
                siblings.entry((file, dir)).or_default().insert(other);
            }
        }
    }
    siblings
        .into_iter()
        .filter(|(_, siblings)| siblings.len() >= 2)
        .map(|((file, dir), siblings)| group(commits, changes[file], file, dir, &siblings))
        .filter(|group| group.shared >= MIN_SHARED_COMMITS)
        .filter(|group| group.percent() >= MIN_COUPLING_PERCENT)
        .collect()
}

/// `file`, changed in `changes` commits, with `siblings` in `dir` as a whole.
fn group(
    commits: &[&BTreeSet<PathBuf>],
    changes: usize,
    file: &PathBuf,
    dir: &Path,
    siblings: &BTreeSet<&PathBuf>,
) -> Pair {
    let mut each: BTreeMap<&PathBuf, usize> = BTreeMap::new();
    let (mut sibling_changes, mut shared) = (0, 0);
    for files in commits {
        let changed: Vec<&PathBuf> = siblings
            .iter()
            .copied()
            .filter(|s| files.contains(*s))
            .collect();
        if changed.is_empty() {
            continue;
        }
        sibling_changes += 1;
        if files.contains(file) {
            shared += 1;
            changed
                .into_iter()
                .for_each(|s| *each.entry(s).or_default() += 1);
        }
    }
    let mut siblings: Vec<(PathBuf, usize)> =
        each.into_iter().map(|(s, n)| (s.clone(), n)).collect();
    siblings.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Pair {
        paths: [file.clone(), directory(dir)],
        changes: [changes, sibling_changes],
        shared,
        siblings,
        review: Review::default(),
    }
}

/// `dir` ending in `/`, to tell it from a file wherever it's shown.
fn directory(dir: &Path) -> PathBuf {
    if dir.as_os_str().is_empty() {
        PathBuf::from("./")
    } else {
        dir.join("")
    }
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
