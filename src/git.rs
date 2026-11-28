use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use ignore::overrides::Override;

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
pub fn removed_lines(root: &Path, from: &str, to: &str) -> io::Result<HashMap<PathBuf, usize>> {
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
