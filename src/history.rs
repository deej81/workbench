use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use ignore::overrides::Override;

use crate::files;

// A commit that removes or rewrites at least this share of a file's lines replaces
// most of the code its earlier changes touched, so the change count starts again.
// Set below a half so that splitting a file roughly in two counts as a rewrite.
const REWRITE_PERCENT: usize = 40;

pub struct Commit {
    pub id: String,
    pub time: i64,
    pub date: String,
}

/// First-parent history of HEAD, oldest first.
pub fn commits(root: &Path) -> io::Result<Vec<Commit>> {
    if git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err() {
        return Err(io::Error::other("no commits yet"));
    }
    let log = git(
        root,
        &["log", "--first-parent", "--format=%H %ct %cs", "HEAD"],
    )?;
    let mut commits: Vec<Commit> = log
        .lines()
        .rev()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            Some(Commit {
                id: fields.next()?.to_string(),
                time: fields.next()?.parse().ok()?,
                date: fields.next()?.to_string(),
            })
        })
        .collect();
    // Rebases and cherry-picks can leave commit dates out of order.
    commits.sort_by_key(|commit| commit.time);
    Ok(commits)
}

/// Reads file lengths at past commits. Most blobs are unchanged from one commit
/// to the next, so each is only read and counted once.
///
/// Commits must be read oldest first, because a file counts as changed when its
/// blob differs from the one in the commit read before.
pub struct History {
    root: PathBuf,
    ignored: Override,
    cat_file: Child,
    requests: ChildStdin,
    responses: BufReader<ChildStdout>,
    lines_by_blob: HashMap<String, Option<usize>>,
    changes_since: i64,
    previous_commit: Option<String>,
    previous_blobs: HashMap<PathBuf, String>,
    changes: HashMap<PathBuf, usize>,
}

impl History {
    /// Only commits at or after `changes_since` count towards `changes`.
    pub fn open(root: &Path, changes_since: i64) -> io::Result<Self> {
        let mut cat_file = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let requests = cat_file.stdin.take().expect("stdin is piped");
        let responses = BufReader::new(cat_file.stdout.take().expect("stdout is piped"));
        Ok(History {
            root: root.to_path_buf(),
            ignored: files::ignored(root),
            cat_file,
            requests,
            responses,
            lines_by_blob: HashMap::new(),
            changes_since,
            previous_commit: None,
            previous_blobs: HashMap::new(),
            changes: HashMap::new(),
        })
    }

    /// The number of commits read so far that added or modified each file, counted
    /// from the file's most recent rewrite.
    pub fn changes(&self) -> &HashMap<PathBuf, usize> {
        &self.changes
    }

    pub fn file_lengths(&mut self, commit: &Commit) -> io::Result<Vec<(PathBuf, usize)>> {
        let tree = git(&self.root, &["ls-tree", "-r", "-z", &commit.id])?;
        let in_window = commit.time >= self.changes_since;
        // Diffs are only needed to spot rewrites, which only matter inside the window.
        let removed = match (&self.previous_commit, in_window) {
            (Some(previous), true) => removed_lines(&self.root, previous, &commit.id)?,
            _ => HashMap::new(),
        };
        let mut blobs = HashMap::new();
        let mut lengths = Vec::new();
        for entry in tree.split_terminator('\0') {
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let mut meta = meta.split(' ');
            let (Some(mode), Some("blob"), Some(blob)) = (meta.next(), meta.next(), meta.next())
            else {
                continue;
            };
            let path = PathBuf::from(path);
            // Symlinks and hidden files are skipped by the working tree walk, so
            // they are skipped here too to keep HEAD consistent with it.
            if mode == "120000"
                || is_hidden(&path)
                || self.ignored.matched(&path, false).is_ignore()
            {
                continue;
            }
            if let Some(lines) = self.line_count(blob)? {
                let previous_blob = self.previous_blobs.get(&path);
                if in_window && previous_blob.is_none_or(|b| b != blob) {
                    let previous_lines = previous_blob
                        .and_then(|b| self.lines_by_blob.get(b).copied().flatten())
                        .unwrap_or(0);
                    let rewritten = previous_lines > 0
                        && removed.get(&path).copied().unwrap_or(0) * 100
                            >= previous_lines * REWRITE_PERCENT;
                    let count = self.changes.entry(path.clone()).or_default();
                    *count = if rewritten { 1 } else { *count + 1 };
                }
                blobs.insert(path.clone(), blob.to_string());
                lengths.push((path, lines));
            }
        }
        self.previous_blobs = blobs;
        self.previous_commit = Some(commit.id.clone());
        Ok(lengths)
    }

    fn line_count(&mut self, blob: &str) -> io::Result<Option<usize>> {
        if let Some(&lines) = self.lines_by_blob.get(blob) {
            return Ok(lines);
        }
        writeln!(self.requests, "{blob}")?;
        self.requests.flush()?;
        let mut header = String::new();
        self.responses.read_line(&mut header)?;
        let size: usize = header
            .split_whitespace()
            .nth(2)
            .and_then(|size| size.parse().ok())
            .ok_or_else(|| io::Error::other(format!("unexpected cat-file output: {header}")))?;
        // cat-file follows each blob with a newline that isn't part of it.
        let mut contents = vec![0; size + 1];
        self.responses.read_exact(&mut contents)?;
        contents.pop();
        let lines = files::line_count(&contents);
        self.lines_by_blob.insert(blob.to_string(), lines);
        Ok(lines)
    }
}

impl Drop for History {
    fn drop(&mut self) {
        let _ = self.cat_file.kill();
        let _ = self.cat_file.wait();
    }
}

/// Lines removed from each file between two commits. A modified line counts as
/// removed, so rewrites show up even when a file keeps its length.
fn removed_lines(root: &Path, from: &str, to: &str) -> io::Result<HashMap<PathBuf, usize>> {
    let diff = git(root, &["diff-tree", "-r", "-z", "--numstat", from, to])?;
    Ok(diff
        .split_terminator('\0')
        .filter_map(|entry| {
            let mut fields = entry.splitn(3, '\t');
            let _added = fields.next()?;
            let removed = fields.next()?.parse().ok()?;
            Some((PathBuf::from(fields.next()?), removed))
        })
        .collect())
}

fn is_hidden(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
}

fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn git_in(dir: &Path) -> Command {
        let mut command = Command::new("git");
        // The user's global config may sign commits, which is slow or prompts.
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"]);
        command
    }

    fn run(dir: &Path, args: &[&str]) {
        assert!(git_in(dir).args(args).status().unwrap().success());
    }

    fn commit_at(dir: &Path, time: i64) {
        let status = git_in(dir)
            .env("GIT_COMMITTER_DATE", format!("@{time} +0000"))
            .args(["commit", "--quiet", "--allow-empty", "-m", "change"])
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn counts_changes_from_window_start() {
        let dir = std::env::temp_dir().join(format!("workbench-changes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "--quiet"]);

        fs::write(dir.join("a.rs"), "1\n").unwrap();
        fs::write(dir.join("b.rs"), "1\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 1000);

        fs::write(dir.join("a.rs"), "1\n2\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 2000);

        fs::write(dir.join("a.rs"), "1\n2\n3\n").unwrap();
        fs::write(dir.join("c.rs"), "1\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 3000);

        commit_at(&dir, 4000);

        let mut history = History::open(&dir, 2000).unwrap();
        for commit in commits(&dir).unwrap() {
            history.file_lengths(&commit).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();

        // b.rs only changed when it was added, before the window.
        let expected = HashMap::from([(PathBuf::from("a.rs"), 2), (PathBuf::from("c.rs"), 1)]);
        assert_eq!(history.changes(), &expected);
    }

    #[test]
    fn restarts_changes_after_a_rewrite() {
        let dir = std::env::temp_dir().join(format!("workbench-rewrite-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "--quiet"]);

        let numbered =
            |from: usize, to: usize| -> String { (from..to).map(|n| format!("{n}\n")).collect() };
        fs::write(dir.join("a.rs"), numbered(0, 10)).unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 1000);

        fs::write(dir.join("a.rs"), numbered(0, 9) + "changed\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 2000);

        // Four of ten lines replaced is a rewrite.
        fs::write(dir.join("a.rs"), numbered(0, 6) + &numbered(100, 104)).unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 3000);

        fs::write(
            dir.join("a.rs"),
            numbered(0, 6) + &numbered(100, 103) + "end\n",
        )
        .unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 4000);

        let mut history = History::open(&dir, 0).unwrap();
        for commit in commits(&dir).unwrap() {
            history.file_lengths(&commit).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();

        // The rewrite and the small change after it.
        assert_eq!(
            history.changes(),
            &HashMap::from([(PathBuf::from("a.rs"), 2)])
        );
    }

    #[test]
    fn reads_file_lengths_at_each_commit() {
        let dir = std::env::temp_dir().join(format!("workbench-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".github")).unwrap();
        run(&dir, &["init", "--quiet"]);

        fs::write(dir.join("a.rs"), "one\ntwo\n").unwrap();
        fs::write(dir.join("b.rs"), "one").unwrap();
        fs::write(dir.join("Cargo.lock"), "lock\n").unwrap();
        fs::write(dir.join("image.png"), b"\x89PNG\0").unwrap();
        fs::write(dir.join(".github").join("ci.yml"), "ci\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "--quiet", "-m", "first"]);

        fs::write(dir.join("b.rs"), "one\ntwo\nthree\n").unwrap();
        run(&dir, &["commit", "--quiet", "-am", "second"]);

        let commits = commits(&dir).unwrap();
        assert_eq!(commits.len(), 2);
        let mut history = History::open(&dir, 0).unwrap();
        let lengths: Vec<_> = commits
            .iter()
            .map(|commit| history.file_lengths(commit).unwrap())
            .collect();
        fs::remove_dir_all(&dir).unwrap();

        let file = |path: &str, lines| (PathBuf::from(path), lines);
        assert_eq!(lengths[0], vec![file("a.rs", 2), file("b.rs", 1)]);
        assert_eq!(lengths[1], vec![file("a.rs", 2), file("b.rs", 3)]);
        // a.rs is unchanged, so only the new b.rs blob is read in the second commit.
        assert_eq!(history.lines_by_blob.len(), 4);
    }
}
