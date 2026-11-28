use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ignore::overrides::Override;

use super::built_in::Measures;
use super::{Engine, Health};
use crate::files;
use crate::git::{removed_lines, tree_files, Blobs, Commit};

// A commit that removes or rewrites at least this share of a file's lines replaces
// most of the code its earlier changes touched, so the change count starts again.
// Set below a half so that splitting a file roughly in two counts as a rewrite.
const REWRITE_PERCENT: usize = 40;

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

#[cfg(test)]
mod tests;
