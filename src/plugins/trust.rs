use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{command_hash, covered, Hash};
use crate::config::{self, Measure};

/// A plugin measure just trusted, with the files its trust covers.
pub struct Trusted<'a> {
    pub name: &'a str,
    pub command: &'a str,
    pub files: Vec<String>,
}

/// The plugin commands the user has trusted, recorded outside any repo so a
/// repo can't trust its own.
pub struct Trust {
    file: PathBuf,
    keys: HashSet<Hash>,
}

impl Trust {
    /// From `$XDG_STATE_HOME/workbench/trusted`, or under `~/.local/state`.
    pub fn load() -> io::Result<Trust> {
        let state = env::var_os("XDG_STATE_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".local/state")))
            .ok_or_else(|| {
                io::Error::other(
                    "neither XDG_STATE_HOME nor HOME is set, so trust can't be recorded",
                )
            })?;
        Trust::load_from(state.join("workbench/trusted"))
    }

    pub(crate) fn load_from(file: PathBuf) -> io::Result<Trust> {
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err),
        };
        let keys = text.lines().filter_map(unhex).collect();
        Ok(Trust { file, keys })
    }

    /// Plugin measures that aren't trusted here, as their names and commands.
    pub fn untrusted<'a>(
        &self,
        root: &Path,
        measures: &'a BTreeMap<String, Measure>,
    ) -> io::Result<Vec<(&'a str, &'a str)>> {
        let mut untrusted = Vec::new();
        for (name, command) in plugins(measures) {
            if !self.trusts(root, command_hash(root, command)?) {
                untrusted.push((name, command));
            }
        }
        Ok(untrusted)
    }

    /// Trusts every plugin measure as it is now, returning those that weren't
    /// already.
    pub fn trust<'a>(
        &mut self,
        root: &Path,
        measures: &'a BTreeMap<String, Measure>,
    ) -> io::Result<Vec<Trusted<'a>>> {
        let mut added = Vec::new();
        let mut lines = String::new();
        for (name, command) in plugins(measures) {
            let key = trust_key(root, command_hash(root, command)?);
            if self.keys.insert(key) {
                added.push(Trusted {
                    name,
                    command,
                    files: covered(root, command)?,
                });
                lines.push_str(&hex(&key));
                lines.push('\n');
            }
        }
        if !lines.is_empty() {
            fs::create_dir_all(self.file.parent().expect("the file is in a directory"))?;
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file)?
                .write_all(lines.as_bytes())?;
        }
        Ok(added)
    }

    pub(super) fn trusts(&self, root: &Path, command_hash: Hash) -> bool {
        self.keys.contains(&trust_key(root, command_hash))
    }
}

/// The notice for plugin measures skipped as untrusted.
pub fn untrusted_notice(untrusted: &[(&str, &str)]) -> String {
    let mut notice = String::from("workbench: skipped plugin measures that aren't trusted here:\n");
    for (name, command) in untrusted {
        notice.push_str(&format!("  {name}: {command}\n"));
    }
    notice.push_str("Review them, and any scripts they run, then run `workbench trust`.\n");
    notice
}

fn plugins(measures: &BTreeMap<String, Measure>) -> impl Iterator<Item = (&str, &str)> {
    measures
        .iter()
        .filter_map(|(name, measure)| match &measure.command {
            config::Command::Script(command) => Some((name.as_str(), command.as_str())),
            config::Command::BuiltIn(_) => None,
        })
}

// Includes the repo, so trusting a command in one repo doesn't trust it in
// another, where the files it reads may differ.
fn trust_key(root: &Path, command_hash: Hash) -> Hash {
    let mut hasher = Sha256::new();
    let root = root.as_os_str().as_encoded_bytes();
    hasher.update((root.len() as u64).to_le_bytes());
    hasher.update(root);
    hasher.update(command_hash);
    hasher.finalize().into()
}

fn hex(hash: &Hash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Hash> {
    let mut hash = [0; 32];
    if text.len() != 64 {
        return None;
    }
    for (byte, pair) in hash.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(hash)
}
