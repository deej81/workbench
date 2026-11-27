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
            ignored: files::ignored(root, files::Check::Metrics)?,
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
                    let previous_lines = previous_blob
                        .and_then(|b| self.measured.get(&path)?.get(b)?.as_ref())
                        .map_or(0, |(m, _)| m.lines);
                    let rewritten = previous_lines > 0
                        && removed.get(&path).copied().unwrap_or(0) * 100
                            >= previous_lines * REWRITE_PERCENT;
                    let count = self.changes.entry(path.clone()).or_default();
                    *count = if rewritten { 1 } else { *count + 1 };
                }
                blobs.insert(path.clone(), blob);
                measured.push((path, measures));
            }
        }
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
        self.previous_blobs = blobs;
        self.previous_commit = Some(commit.id.clone());
        self.commits_read += 1;
        Ok(measured)
    }

    fn measure(&mut self, path: &Path, blob: &str) -> io::Result<Option<Measured>> {
        if let Some(measured) = self.measured.get(path).and_then(|blobs| blobs.get(blob)) {
            return Ok(measured.clone());
        }
        let bytes = self.blobs.read(blob)?;
        let functions = files::functions(path, &bytes);
        let measured = match files::measure_with(&bytes, functions.as_deref()) {
            Some(measures) => {
                let health = self
                    .engine
                    .evaluate(path, &bytes, &measures, functions.as_deref());
                Some((measures, Rc::new(health)))
            }
            None => None,
        };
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

fn is_hidden(path: &Path) -> bool {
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
mod tests {
    use super::*;
    use std::fs;

    use crate::health::{Reading, Values};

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
            history.file_measures(&commit).unwrap();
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
            history.file_measures(&commit).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();

        // The rewrite and the small change after it.
        assert_eq!(
            history.changes(),
            &HashMap::from([(PathBuf::from("a.rs"), 2)])
        );
    }

    #[test]
    fn measures_files_at_each_commit() {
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
        let measured: Vec<_> = commits
            .iter()
            .map(|commit| history.file_measures(commit).unwrap())
            .collect();
        fs::remove_dir_all(&dir).unwrap();

        let file = |path: &str, lines| {
            (
                PathBuf::from(path),
                Measures {
                    lines,
                    complexity: 0,
                    longest_function: Some(0),
                    nesting: Some(0),
                },
            )
        };
        assert_eq!(measured[0], vec![file("a.rs", 2), file("b.rs", 1)]);
        assert_eq!(measured[1], vec![file("a.rs", 2), file("b.rs", 3)]);
        // a.rs is unchanged, so only the new b.rs blob is read in the second commit.
        assert_eq!(
            history.measured.values().map(HashMap::len).sum::<usize>(),
            4
        );
    }

    #[test]
    fn identical_files_are_measured_at_their_own_paths() {
        let dir = std::env::temp_dir().join(format!("workbench-same-blob-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("lib")).unwrap();
        run(&dir, &["init", "--quiet"]);
        let config = r#"
            [[measure]]
            name = "file_lines"
            about = "a"
            command = "workbench measure file-lines"
            paths = ["src/"]
            warn = 0
            fail = 1
        "#;
        fs::write(dir.join(".workbench/config.toml"), config).unwrap();
        fs::write(dir.join("src/a.rs"), "1\n").unwrap();
        fs::write(dir.join("lib/a.rs"), "1\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 1000);

        let mut history = History::open(&dir, 0).unwrap();
        for commit in commits(&dir).unwrap() {
            history.file_measures(&commit).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();

        let versions = history.into_versions();
        let health = |path: &str| versions[Path::new(path)][0].health.clone().unwrap();
        assert_eq!(health("src/a.rs").score, Some(8.0));
        assert_eq!(health("lib/a.rs").score, Some(10.0));
        assert!(health("lib/a.rs").readings.is_empty());
    }

    #[test]
    fn records_versions_only_when_a_file_changes() {
        let dir = std::env::temp_dir().join(format!("workbench-versions-{}", std::process::id()));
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

        commit_at(&dir, 3000);

        run(&dir, &["rm", "--quiet", "b.rs"]);
        commit_at(&dir, 4000);

        // The same length with different content is still a new version.
        fs::write(dir.join("a.rs"), "1\n3\n").unwrap();
        fs::write(dir.join("b.rs"), "1\n2\n3\n").unwrap();
        run(&dir, &["add", "."]);
        commit_at(&dir, 5000);

        let mut history = History::open(&dir, 0).unwrap();
        for commit in commits(&dir).unwrap() {
            history.file_measures(&commit).unwrap();
        }
        fs::remove_dir_all(&dir).unwrap();

        let version = |commit, lines: Option<usize>| Version {
            commit,
            measures: lines.map(|lines| Measures {
                lines,
                complexity: 0,
                longest_function: Some(0),
                nesting: Some(0),
            }),
            health: lines.map(|lines| {
                let reading = |measure: &str, values| Reading {
                    measure: measure.into(),
                    values,
                };
                Rc::new(Health {
                    score: Some(10.0),
                    readings: vec![
                        reading("file_lines", Values::File(lines)),
                        reading("function_lines", Values::Functions(Vec::new())),
                        reading("nesting_depth", Values::Functions(Vec::new())),
                    ],
                    errors: Vec::new(),
                })
            }),
        };
        let expected = HashMap::from([
            (
                PathBuf::from("a.rs"),
                vec![
                    version(0, Some(1)),
                    version(1, Some(2)),
                    version(4, Some(2)),
                ],
            ),
            (
                PathBuf::from("b.rs"),
                vec![version(0, Some(1)), version(3, None), version(4, Some(3))],
            ),
        ]);
        assert_eq!(history.into_versions(), expected);
    }
}
