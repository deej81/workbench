use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;

use ignore::overrides::Override;

use crate::files::{self, Measures};
use crate::health::{Engine, Health};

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

/// A file version's measures and health.
type Measured = (Measures, Rc<Health>);

/// Measures files at past commits. Most blobs are unchanged from one commit to
/// the next, so each is only read and measured once at each path. Not once
/// overall, because measures depend on the path too, like the language its
/// extension picks or the paths a measure is limited to.
///
/// Commits must be read oldest first, because a file counts as changed when its
/// blob differs from the one in the commit read before.
pub struct History {
    root: PathBuf,
    ignored: Override,
    blobs: Blobs,
    engine: Engine,
    /// By path, then blob.
    measured: HashMap<PathBuf, HashMap<String, Option<Measured>>>,
    changes_since: i64,
    previous_commit: Option<String>,
    previous_blobs: HashMap<PathBuf, String>,
    changes: HashMap<PathBuf, usize>,
    commits_read: usize,
    versions: HashMap<PathBuf, Vec<Version>>,
}

/// A path's measures from a commit until its next version. Recorded only when
/// the blob changes, so memory grows with changes rather than commits × files.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// Index of the commit, in the order commits were read.
    pub commit: usize,
    /// `None` from when the path is deleted or becomes binary.
    pub measures: Option<Measures>,
    /// Shared with every version of the same blob. `None` with `measures`.
    pub health: Option<Rc<Health>>,
}

impl History {
    /// Only commits at or after `changes_since` count towards `changes`.
    pub fn open(root: &Path, changes_since: i64) -> io::Result<Self> {
        Ok(History {
            root: root.to_path_buf(),
            ignored: files::ignored(root, files::Check::Measures)?,
            blobs: Blobs::open(root)?,
            engine: Engine::open(root)?,
            measured: HashMap::new(),
            changes_since,
            previous_commit: None,
            previous_blobs: HashMap::new(),
            changes: HashMap::new(),
            commits_read: 0,
            versions: HashMap::new(),
        })
    }

    /// The number of commits read so far that added or modified each file, counted
    /// from the file's most recent rewrite.
    pub fn changes(&self) -> &HashMap<PathBuf, usize> {
        &self.changes
    }

    /// The health of `path` as of the last commit read, `None` if it wasn't
    /// there.
    pub fn health(&self, path: &Path) -> Option<&Rc<Health>> {
        self.versions.get(path)?.last()?.health.as_ref()
    }

    /// Every path's versions in the commits read so far, oldest first.
    pub fn into_versions(self) -> HashMap<PathBuf, Vec<Version>> {
        self.versions
    }

    pub fn file_measures(&mut self, commit: &Commit) -> io::Result<Vec<(PathBuf, Measures)>> {
        let in_window = commit.time >= self.changes_since;
        // Diffs are only needed to spot rewrites, which only matter inside the window.
        let removed = match (&self.previous_commit, in_window) {
            (Some(previous), true) => removed_lines(&self.root, previous, &commit.id)?,
            _ => HashMap::new(),
        };
        let mut blobs = HashMap::new();
        let mut measured = Vec::new();
        for (path, blob) in tree_files(&self.root, &self.ignored, &commit.id)? {
            if let Some((measures, health)) = self.measure(&path, &blob)? {
                let previous_blob = self.previous_blobs.get(&path);
                let changed = previous_blob.is_none_or(|b| *b != blob);
                if changed {
                    self.versions
                        .entry(path.clone())
                        .or_default()
                        .push(Version {
                            commit: self.commits_read,
                            measures: Some(measures),
                            health: Some(health),
                        });
                }
                if in_window && changed {
                    let rewritten = self.rewritten(&path, previous_blob, &removed);
                    let count = self.changes.entry(path.clone()).or_default();
                    *count = if rewritten { 1 } else { *count + 1 };
                }
                blobs.insert(path.clone(), blob);
                measured.push((path, measures));
            }
        }
        self.record_missing(&blobs);
        self.previous_blobs = blobs;
        self.previous_commit = Some(commit.id.clone());
        self.commits_read += 1;
        Ok(measured)
    }

    fn rewritten(
        &self,
        path: &Path,
        previous_blob: Option<&String>,
        removed: &HashMap<PathBuf, usize>,
    ) -> bool {
        let previous_lines = previous_blob
            .and_then(|b| self.measured.get(path)?.get(b)?.as_ref())
            .map_or(0, |(m, _)| m.lines);
        previous_lines > 0
            && removed.get(path).copied().unwrap_or(0) * 100 >= previous_lines * REWRITE_PERCENT
    }

    fn record_missing(&mut self, blobs: &HashMap<PathBuf, String>) {
        for path in self.previous_blobs.keys() {
            if !blobs.contains_key(path) {
                let versions = self
                    .versions
                    .get_mut(path)
                    .expect("read paths have versions");
                versions.push(Version {
                    commit: self.commits_read,
                    measures: None,
                    health: None,
                });
            }
        }
    }

    fn measure(&mut self, path: &Path, blob: &str) -> io::Result<Option<Measured>> {
        if let Some(measured) = self.measured.get(path).and_then(|blobs| blobs.get(blob)) {
            return Ok(measured.clone());
        }
        let bytes = self.blobs.read(blob)?;
        let measured = self
            .engine
            .measure_file(path, &bytes)
            .map(|(measures, health)| (measures, Rc::new(health)));
        self.measured
            .entry(path.to_path_buf())
            .or_default()
            .insert(blob.to_string(), measured.clone());
        Ok(measured)
    }
}

/// Paths and blob ids of the files worth analysing at a commit.
pub fn tree_files(
    root: &Path,
    ignored: &Override,
    commit: &str,
) -> io::Result<Vec<(PathBuf, String)>> {
    let tree = git(root, &["ls-tree", "-r", "-z", commit])?;
    Ok(tree
        .split_terminator('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut meta = meta.split(' ');
            let (Some(mode), Some("blob"), Some(blob)) = (meta.next(), meta.next(), meta.next())
            else {
                return None;
            };
            let path = PathBuf::from(path);
            // Symlinks and hidden files are skipped by the working tree walk, so
            // they are skipped here too to keep commits consistent with it.
            if mode == "120000" || is_hidden(&path) || ignored.matched(&path, false).is_ignore() {
                return None;
            }
            Some((path, blob.to_string()))
        })
        .collect())
}

/// Reads blobs through one long-running `git cat-file`, because starting a
/// process per blob is slow across a whole repo.
pub struct Blobs {
    cat_file: Child,
    requests: ChildStdin,
    responses: BufReader<ChildStdout>,
}

impl Blobs {
    pub fn open(root: &Path) -> io::Result<Self> {
        let mut cat_file = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let requests = cat_file.stdin.take().expect("stdin is piped");
        let responses = BufReader::new(cat_file.stdout.take().expect("stdout is piped"));
        Ok(Blobs {
            cat_file,
            requests,
            responses,
        })
    }

    pub fn read(&mut self, blob: &str) -> io::Result<Vec<u8>> {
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
        Ok(contents)
    }
}

impl Drop for Blobs {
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

pub fn is_hidden(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
}

pub fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    // Without this, `git diff` may rewrite the index to refresh its cached file
    // stats, and workbench should only ever read the repo.
    let output = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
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
mod tests;
