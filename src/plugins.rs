// Plugin measures: commands from a repo's config, given a file, that print a
// number. A repo's config is anyone's to write, so they only run once the user
// has trusted them, like direnv.

use std::collections::HashMap;
use std::env;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Long enough for a slow script on a big file, short enough that a hung one
/// doesn't stall a check for long.
pub const TIMEOUT: Duration = Duration::from_secs(10);

type Hash = [u8; 32];

/// Runs plugin measures, each command at most once per file version.
pub struct Runner {
    root: PathBuf,
    trust: Trust,
    timeout: Duration,
    /// Holds the copies of files passed to commands. It's created private to
    /// this user, so others can neither read the copies nor plant files there.
    dir: PathBuf,
    copies: AtomicUsize,
    commands: Mutex<HashMap<String, Hash>>,
    /// By the hash of a file's contents, the hash of the command, and the
    /// file's path, which commands can read from `WORKBENCH_PATH`.
    results: Mutex<HashMap<(Hash, Hash, PathBuf), usize>>,
}

impl Runner {
    pub fn new(root: &Path) -> io::Result<Runner> {
        Runner::open(root, Trust::load()?)
    }

    pub(crate) fn open(root: &Path, trust: Trust) -> io::Result<Runner> {
        static RUNNERS: AtomicUsize = AtomicUsize::new(0);
        let dir = loop {
            let n = RUNNERS.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("workbench-{}-{n}", process::id()));
            // Creating rather than reusing it means nobody else made it first.
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => break dir,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        };
        Ok(Runner {
            root: root.to_path_buf(),
            trust,
            timeout: TIMEOUT,
            dir,
            copies: AtomicUsize::new(0),
            commands: Mutex::default(),
            results: Mutex::default(),
        })
    }

    /// What `command` prints for `bytes`, the contents of `path` relative to
    /// the repo root at some commit, or `None` if the user hasn't trusted it.
    /// Errors name the measure and the file.
    pub fn run(
        &self,
        name: &str,
        command: &str,
        path: &Path,
        bytes: &[u8],
    ) -> io::Result<Option<usize>> {
        let command_hash = self.command_hash(command)?;
        if !self.trust.trusts(&self.root, command_hash) {
            return Ok(None);
        }
        let key = (
            Sha256::digest(bytes).into(),
            command_hash,
            path.to_path_buf(),
        );
        if let Some(&value) = self.results.lock().unwrap().get(&key) {
            return Ok(Some(value));
        }
        let value = self.measure(command, path, bytes).map_err(|detail| {
            io::Error::other(format!("measure {name} on {}: {detail}", path.display()))
        })?;
        self.results.lock().unwrap().insert(key, value);
        Ok(Some(value))
    }

    fn command_hash(&self, command: &str) -> io::Result<Hash> {
        if let Some(&hash) = self.commands.lock().unwrap().get(command) {
            return Ok(hash);
        }
        let hash = command_hash(&self.root, command)?;
        self.commands
            .lock()
            .unwrap()
            .insert(command.to_string(), hash);
        Ok(hash)
    }

    fn measure(&self, command: &str, path: &Path, bytes: &[u8]) -> Result<usize, String> {
        let file_name = path.file_name().ok_or("the path has no file name")?;
        // A directory per copy, so it keeps the file's own name, which some
        // commands go by.
        let dir = self
            .dir
            .join(self.copies.fetch_add(1, Ordering::Relaxed).to_string());
        let copy = dir.join(file_name);
        let written = fs::create_dir(&dir).and_then(|()| fs::write(&copy, bytes));
        let output = match written {
            Ok(()) => self.execute(command, path, &copy),
            Err(err) => Err(format!("couldn't write a copy to measure: {err}")),
        };
        let _ = fs::remove_dir_all(&dir);
        let (stdout, stderr) = output?;
        let printed = String::from_utf8_lossy(&stdout);
        let printed = printed.trim();
        if printed.is_empty() {
            return Err(format!("`{command}` printed nothing{stderr}"));
        }
        printed
            .parse()
            .map_err(|_| format!("`{command}` printed {printed:?}, not one whole number{stderr}"))
    }

    /// The command's stdout, and its stderr ready to append to an error.
    fn execute(
        &self,
        command: &str,
        path: &Path,
        copy: &Path,
    ) -> Result<(Vec<u8>, String), String> {
        let mut child = self.spawn(command, path, copy)?;
        let Ok((out, errors)) = read_output(&mut child).recv_timeout(self.timeout) else {
            unsafe {
                libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
            }
            let _ = child.wait();
            return Err(format!(
                "`{command}` took longer than {}s",
                self.timeout.as_secs_f64()
            ));
        };
        let status = child
            .wait()
            .map_err(|err| format!("couldn't run `{command}`: {err}"))?;
        let errors = String::from_utf8_lossy(&errors);
        let errors = match errors.trim() {
            "" => String::new(),
            errors => format!(", and on stderr: {errors}"),
        };
        if !status.success() {
            return Err(format!("`{command}` failed with {status}{errors}"));
        }
        Ok((out, errors))
    }

    fn spawn(&self, command: &str, path: &Path, copy: &Path) -> Result<Child, String> {
        // One-liners read the contents on stdin, and scripts are given the copy
        // as $1. It's never put into the script, so no file name can inject
        // shell code.
        Command::new("sh")
            .arg("-c")
            .arg(command)
            .arg("workbench")
            .arg(copy)
            .current_dir(&self.root)
            .env("WORKBENCH_PATH", path)
            // From the copy rather than a pipe, as main restores SIGPIPE, which would
            // kill workbench when a command doesn't read all its input.
            .stdin(
                File::open(copy)
                    .map_err(|err| format!("couldn't read the copy to measure: {err}"))?,
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own process group, so a timeout can kill whatever sh started.
            .process_group(0)
            .spawn()
            .map_err(|err| format!("couldn't run sh: {err}"))
    }
}

/// Receives the child's stdout and stderr once it closes both, read on threads
/// so a command that never does can be timed out.
fn read_output(child: &mut Child) -> mpsc::Receiver<(Vec<u8>, Vec<u8>)> {
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            text
        });
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = sender.send((out, errors.join().unwrap_or_default()));
    });
    receiver
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Where a repo keeps its plugin scripts.
pub const SCRIPTS: &str = ".workbench/measures";

/// The command, and the contents of each file it covers, so that editing a
/// script both re-measures and needs trusting again.
fn command_hash(root: &Path, command: &str) -> io::Result<Hash> {
    let mut hasher = Sha256::new();
    // Lengths first, so no two different inputs run together the same way.
    let mut add = |bytes: &[u8]| {
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    add(command.as_bytes());
    for file in covered(root, command)? {
        add(file.as_bytes());
        add(&fs::read(root.join(&file))?);
    }
    Ok(hasher.finalize().into())
}

/// The files a command's hash covers: those it names as a word, then every
/// file under `SCRIPTS`, which catches scripts reached some other way, like
/// from another script or by a quoted path.
pub fn covered(root: &Path, command: &str) -> io::Result<Vec<String>> {
    let mut files: Vec<String> = command
        .split_whitespace()
        .filter(|word| root.join(word).is_file())
        .map(str::to_string)
        .collect();
    let mut scripts = Vec::new();
    files_under(root, Path::new(SCRIPTS), &mut scripts)?;
    scripts.sort();
    for script in scripts {
        if !files.contains(&script) {
            files.push(script);
        }
    }
    Ok(files)
}

fn files_under(root: &Path, dir: &Path, files: &mut Vec<String>) -> io::Result<()> {
    let entries = match fs::read_dir(root.join(dir)) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    for entry in entries {
        let path = dir.join(entry?.file_name());
        let full = root.join(&path);
        if full.is_dir() {
            files_under(root, &path, files)?;
        } else if full.is_file() {
            files.push(path.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

mod trust;

pub use trust::{untrusted_notice, Trust};

#[cfg(test)]
mod tests;
