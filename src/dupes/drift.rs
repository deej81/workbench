use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::thread;

use super::Location;
use crate::history;

// Enough to recognise the commit; `git show` gives the rest.
const MAX_SUBJECT_CHARS: usize = 60;
// Enough to see which copies to check, without big groups costing many tokens.
const MAX_MISSED: usize = 3;

/// A fix that changed some copies and not the others, after all of them
/// existed, so the copies it missed may still need it.
#[derive(Clone)]
pub struct PartialFix {
    pub commit: String,
    pub subject: String,
    /// The copies it didn't change.
    pub missed: Vec<Location>,
}

/// A line naming the newest fix and the copies it missed, if there were any.
pub fn describe_partial_fixes(fixes: &[PartialFix]) -> Option<String> {
    let fix = fixes.first()?;
    let mut missed: Vec<String> = fix
        .missed
        .iter()
        .take(MAX_MISSED)
        .map(|copy| format!("{}:{}", copy.path.display(), copy.lines.start()))
        .collect();
    if fix.missed.len() > MAX_MISSED {
        missed.push(format!("+{} more", fix.missed.len() - MAX_MISSED));
    }
    let subject = match fix.subject.char_indices().nth(MAX_SUBJECT_CHARS) {
        Some((end, _)) => format!("{}…", &fix.subject[..end]),
        None => fix.subject.clone(),
    };
    let mut line = format!(
        "fix missed copies: {} \"{subject}\" didn't change {}",
        fix.commit,
        missed.join(", ")
    );
    if fixes.len() > 1 {
        line.push_str(&format!(", +{} more fixes", fixes.len() - 1));
    }
    Some(line)
}

struct Commit {
    id: String,
    time: i64,
    subject: String,
}

type Key = (PathBuf, RangeInclusive<usize>);

/// The commits that changed each copy's lines, newest first, run in parallel
/// as each is a `git log -L`. Copies in files with uncommitted changes are
/// left out, since their lines may not match HEAD's.
pub struct Logs {
    logs: HashMap<Key, Vec<Commit>>,
}

impl Logs {
    pub fn read<'a>(root: &Path, copies: impl Iterator<Item = &'a Location>) -> io::Result<Self> {
        let dirty = dirty(root)?;
        let keys: Vec<Key> = copies
            .filter(|copy| !dirty.contains(&copy.path))
            .map(|copy| (copy.path.clone(), copy.lines.clone()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let threads = thread::available_parallelism().map_or(1, |n| n.get());
        let chunk = keys.len().div_ceil(threads).max(1);
        let logs = thread::scope(|scope| {
            let handles: Vec<_> = keys
                .chunks(chunk)
                .map(|keys| {
                    scope.spawn(move || {
                        keys.iter()
                            .filter_map(|key| Some((key.clone(), log(root, key)?)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().expect("git log thread panicked"))
                .collect()
        });
        Ok(Logs { logs })
    }

    /// The fixes that changed some of `copies` and not the others, after all
    /// of them existed, newest first. Other commits changing only some copies
    /// are mostly refactoring or formatting, which needn't reach the others.
    pub fn partial_fixes(&self, copies: &[Location]) -> Vec<PartialFix> {
        let Some(logs) = copies
            .iter()
            .map(|copy| self.logs.get(&(copy.path.clone(), copy.lines.clone())))
            .collect::<Option<Vec<_>>>()
        else {
            return Vec::new();
        };
        let Some(all_exist) = all_exist(&logs) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut fixes: Vec<(i64, PartialFix)> = Vec::new();
        for commit in logs.iter().flat_map(|log| log.iter()) {
            if !is_fix(&commit.subject) || commit.time <= all_exist || !seen.insert(&commit.id) {
                continue;
            }
            let missed: Vec<Location> = copies
                .iter()
                .zip(&logs)
                .filter(|(_, log)| !log.iter().any(|c| c.id == commit.id))
                .map(|(copy, _)| copy.clone())
                .collect();
            if !missed.is_empty() {
                fixes.push((
                    commit.time,
                    PartialFix {
                        commit: commit.id.clone(),
                        subject: commit.subject.clone(),
                        missed,
                    },
                ));
            }
        }
        fixes.sort_by_key(|(time, _)| Reverse(*time));
        fixes.into_iter().map(|(_, fix)| fix).collect()
    }
}

// Whole words, so subjects mentioning a prefix or a fixture don't count.
fn is_fix(subject: &str) -> bool {
    const WORDS: [&str; 8] = [
        "fix", "fixes", "fixed", "fixing", "bugfix", "bugfixes", "hotfix", "hotfixes",
    ];
    subject
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| WORDS.contains(&word))
}

/// When the last of the copies was written, as the oldest commit to change a
/// copy's lines is the one that wrote it.
fn all_exist(logs: &[&Vec<Commit>]) -> Option<i64> {
    logs.iter()
        .map(|log| log.last().map(|c| c.time))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

/// `None` where git can't follow the lines, which leaves the copy unknown
/// rather than failing the report.
fn log(root: &Path, (path, lines): &Key) -> Option<Vec<Commit>> {
    let range = format!("{},{}:{}", lines.start(), lines.end(), path.display());
    let out = history::git(
        root,
        &[
            "log",
            "-L",
            &range,
            "--no-patch",
            "--format=%h%x09%ct%x09%s",
        ],
    )
    .ok()?;
    out.lines()
        .map(|line| {
            let mut fields = line.splitn(3, '\t');
            Some(Commit {
                id: fields.next()?.to_string(),
                time: fields.next()?.parse().ok()?,
                subject: fields.next().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Files whose working copy differs from HEAD, or that aren't committed.
fn dirty(root: &Path) -> io::Result<HashSet<PathBuf>> {
    let changed = history::git(root, &["diff", "--name-only", "HEAD"]).unwrap_or_default();
    let untracked = history::git(root, &["ls-files", "--others", "--exclude-standard"])?;
    Ok(changed
        .lines()
        .chain(untracked.lines())
        .map(PathBuf::from)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn commit(dir: &Path, time: i64, message: &str) {
        let git = |args: &[&str]| {
            // The user's global config may sign commits, which is slow or prompts.
            let status = Command::new("git")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_COMMITTER_DATE", format!("@{time} +0000"))
                .env("GIT_AUTHOR_DATE", format!("@{time} +0000"))
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        };
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", message]);
    }

    fn copy(path: &str) -> Location {
        Location {
            path: PathBuf::from(path),
            lines: 1..=3,
            bytes: 0..0,
            leaves: 0..0,
        }
    }

    #[test]
    fn fixes_are_whole_words() {
        assert!(is_fix("fix(v4): add missing addIssue"));
        assert!(is_fix("Hotfix for the Windows build"));
        assert!(!is_fix("Strip the prefix from paths"));
        assert!(!is_fix("Update test fixtures"));
    }

    #[test]
    fn finds_fixes_that_missed_copies_after_all_existed() {
        let dir = std::env::temp_dir().join(format!("workbench-drift-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(Command::new("git")
            .args(["init", "--quiet"])
            .arg(&dir)
            .status()
            .unwrap()
            .success());

        fs::write(dir.join("a.rs"), "fn a() {\n    1\n}\n").unwrap();
        commit(&dir, 1000, "Add a");
        // Before b.rs was copied from it, so b.rs has it too.
        fs::write(dir.join("a.rs"), "fn a() {\n    2\n}\n").unwrap();
        commit(&dir, 2000, "Fix a");
        fs::write(dir.join("b.rs"), "fn b() {\n    2\n}\n").unwrap();
        commit(&dir, 3000, "Copy a to b");
        fs::write(dir.join("a.rs"), "fn a() {\n    3\n}\n").unwrap();
        commit(&dir, 4000, "Fix overflow in a");
        fs::write(dir.join("b.rs"), "fn b() {\n    4\n}\n").unwrap();
        commit(&dir, 5000, "Tidy b");

        let copies = [copy("a.rs"), copy("b.rs")];
        let logs = Logs::read(&dir, copies.iter()).unwrap();
        let fixes = logs.partial_fixes(&copies);
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(fixes.len(), 1);
        assert_eq!(fixes[0].subject, "Fix overflow in a");
        let missed: Vec<&Path> = fixes[0].missed.iter().map(|c| c.path.as_path()).collect();
        assert_eq!(missed, [Path::new("b.rs")]);
    }
}
