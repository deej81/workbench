// Plugin measures: commands from a repo's config, given a file, that print a
// number. A repo's config is anyone's to write, so they only run once the user
// has trusted them, like direnv.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::config::{self, Measure};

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
        // One-liners read the contents on stdin, and scripts are given the copy
        // as $1. It's never put into the script, so no file name can inject
        // shell code.
        let mut child = Command::new("sh")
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
            .map_err(|err| format!("couldn't run sh: {err}"))?;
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
        let Ok((out, errors)) = receiver.recv_timeout(self.timeout) else {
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

    fn trusts(&self, root: &Path, command_hash: Hash) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    fn repo(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("workbench-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn measures(commands: &[&str]) -> BTreeMap<String, Measure> {
        commands
            .iter()
            .enumerate()
            .map(|(i, command)| {
                let measure = Measure {
                    about: String::new(),
                    command: config::Command::Script(command.to_string()),
                    paths: Vec::new(),
                    ignore: Vec::new(),
                    warn: 0,
                    fail: 0,
                };
                (format!("m{i}"), measure)
            })
            .collect()
    }

    /// A runner that trusts `commands`, recording trust inside `root`.
    fn runner(root: &Path, commands: &[&str]) -> Runner {
        let mut trust = Trust::load_from(root.join(".state/trusted")).unwrap();
        trust.trust(root, &measures(commands)).unwrap();
        Runner::open(root, trust).unwrap()
    }

    fn run(runner: &Runner, command: &str, path: &str, bytes: &[u8]) -> Result<usize, String> {
        runner
            .run("m", command, Path::new(path), bytes)
            .map(|value| value.expect("the command is trusted"))
            .map_err(|err| err.to_string())
    }

    #[test]
    fn a_command_must_print_one_whole_number_and_succeed() {
        let root = repo("plugin-contract");
        let commands = [
            "grep -c unwrap",
            "echo ' 7 '; true",
            "echo abc; true",
            "echo 1; echo 2; true",
            "echo -1; true",
            "true",
            "echo 3; echo oops >&2; exit 2",
        ];
        let runner = runner(&root, &commands);
        let bytes = b"a.unwrap();\nb.unwrap();\nc\n";
        let results: Vec<_> = commands
            .iter()
            .map(|command| run(&runner, command, "src/a.rs", bytes))
            .collect();
        drop(runner);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            results,
            [
                Ok(2),
                Ok(7),
                Err("measure m on src/a.rs: `echo abc; true` printed \"abc\", not one whole number".to_string()),
                Err("measure m on src/a.rs: `echo 1; echo 2; true` printed \"1\\n2\", not one whole number".to_string()),
                Err("measure m on src/a.rs: `echo -1; true` printed \"-1\", not one whole number".to_string()),
                Err("measure m on src/a.rs: `true` printed nothing".to_string()),
                Err("measure m on src/a.rs: `echo 3; echo oops >&2; exit 2` failed with exit status: 2, and on stderr: oops".to_string()),
            ]
        );
    }

    #[test]
    fn grep_finding_nothing_fails_without_or_true() {
        let root = repo("plugin-grep");
        let commands = ["grep -c unwrap", "grep -c unwrap || true"];
        let runner = runner(&root, &commands);
        let without = run(&runner, commands[0], "a.rs", b"none here\n");
        let with = [b"a.unwrap();\n" as &[u8], b"none here\n"]
            .map(|bytes| run(&runner, commands[1], "a.rs", bytes));
        drop(runner);
        fs::remove_dir_all(&root).unwrap();

        assert!(without.unwrap_err().contains("failed with exit status: 1"));
        assert_eq!(with, [Ok(1), Ok(0)]);
    }

    #[test]
    fn the_copy_keeps_its_name_and_is_both_stdin_and_1_with_the_real_path_in_the_environment() {
        let root = repo("plugin-path");
        let commands = [
            r#"test "$(basename "$1")" = a.test.ts && echo 1"#,
            r#"test "$WORKBENCH_PATH" = src/a.test.ts && echo 1"#,
            r#"cmp -s "$1" - && echo 1"#,
        ];
        let runner = runner(&root, &commands);
        let name = run(&runner, commands[0], "src/a.test.ts", b"");
        let path = run(&runner, commands[1], "src/a.test.ts", b"");
        let same = run(&runner, commands[2], "src/a.test.ts", b"contents\n");
        drop(runner);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(name, Ok(1));
        assert_eq!(path, Ok(1));
        assert_eq!(same, Ok(1));
    }

    #[test]
    fn a_hostile_file_name_is_never_run_as_shell() {
        let root = repo("plugin-hostile");
        let command = r#"test "$(basename "$1")" = '$(touch pwned).rs' && test "$WORKBENCH_PATH" = 'src/$(touch pwned).rs' && echo 1"#;
        let runner = runner(&root, &[command]);
        let result = run(&runner, command, "src/$(touch pwned).rs", b"");
        let dir = runner.dir.clone();
        drop(runner);
        let pwned = root.join("pwned").exists() || dir.join("pwned").exists();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(result, Ok(1));
        assert!(!pwned);
    }

    #[test]
    fn copies_go_in_a_private_directory_removed_afterwards() {
        let root = repo("plugin-private");
        let runner = runner(&root, &[]);
        let dir = runner.dir.clone();
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        drop(runner);
        let removed = !dir.exists();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(mode, 0o700);
        assert!(removed);
    }

    #[test]
    fn a_command_that_runs_too_long_is_stopped() {
        let root = repo("plugin-timeout");
        let command = "sleep 5; echo 1";
        let mut runner = runner(&root, &[command]);
        runner.timeout = Duration::from_millis(200);
        let start = Instant::now();
        let result = run(&runner, command, "src/a.rs", b"");
        let took = start.elapsed();
        drop(runner);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            result,
            Err("measure m on src/a.rs: `sleep 5; echo 1` took longer than 0.2s".to_string())
        );
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn each_command_runs_once_per_file_version() {
        let root = repo("plugin-cache");
        let command = "echo run >> runs; echo 1";
        let runner = runner(&root, &[command]);
        for path in ["a.rs", "b.rs", "a.rs"] {
            assert_eq!(run(&runner, command, path, b"same"), Ok(1));
        }
        assert_eq!(run(&runner, command, "a.rs", b"other"), Ok(1));
        drop(runner);
        let runs = fs::read_to_string(root.join("runs")).unwrap();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(runs.lines().count(), 3);
    }

    #[test]
    fn the_same_contents_at_another_path_are_measured_again() {
        let root = repo("plugin-cache-path");
        let command = r#"case "$WORKBENCH_PATH" in tests/*) echo 0 ;; *) grep -c unwrap ;; esac"#;
        let runner = runner(&root, &[command]);
        let bytes = b"a.unwrap();\n";
        let src = run(&runner, command, "src/a.rs", bytes);
        let tests = run(&runner, command, "tests/a.rs", bytes);
        drop(runner);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(src, Ok(1));
        assert_eq!(tests, Ok(0));
    }

    #[test]
    fn editing_a_script_needs_trusting_again_and_re_measures() {
        let root = repo("plugin-edit");
        fs::write(root.join("count.sh"), "echo 1\n").unwrap();
        let command = "sh count.sh";
        let measures = measures(&[command]);
        let before = command_hash(&root, command).unwrap();
        let trust_file = root.join(".state/trusted");
        Trust::load_from(trust_file.clone())
            .unwrap()
            .trust(&root, &measures)
            .unwrap();
        fs::write(root.join("count.sh"), "echo 2\n").unwrap();
        let after = command_hash(&root, command).unwrap();
        let trust = Trust::load_from(trust_file.clone()).unwrap();
        let untrusted: Vec<_> = trust
            .untrusted(&root, &measures)
            .unwrap()
            .into_iter()
            .map(|(name, command)| (name.to_string(), command.to_string()))
            .collect();
        let skipped = Runner::open(&root, trust)
            .unwrap()
            .run("m", command, Path::new("a.rs"), b"")
            .unwrap();
        let mut trust = Trust::load_from(trust_file.clone()).unwrap();
        let added: Vec<_> = trust
            .trust(&root, &measures)
            .unwrap()
            .into_iter()
            .map(|trusted| trusted.name)
            .collect();
        let rerun = run(&Runner::open(&root, trust).unwrap(), command, "a.rs", b"");
        fs::remove_dir_all(&root).unwrap();

        assert_ne!(before, after);
        assert_eq!(untrusted, [("m0".to_string(), command.to_string())]);
        assert_eq!(skipped, None);
        assert_eq!(added, ["m0"]);
        assert_eq!(rerun, Ok(2));
    }

    #[test]
    fn editing_any_script_in_the_measures_directory_needs_trusting_again() {
        let root = repo("plugin-scripts");
        let scripts = root.join(SCRIPTS);
        fs::create_dir_all(scripts.join("lib")).unwrap();
        fs::write(
            scripts.join("count.sh"),
            "sh .workbench/measures/lib/inner.sh\n",
        )
        .unwrap();
        fs::write(scripts.join("lib/inner.sh"), "echo 1\n").unwrap();
        // Quoted, so not a whole word naming the file.
        let command = r#"sh "./.workbench/measures/count.sh""#;
        let measures = measures(&[command]);
        let trust_file = root.join(".state/trusted");
        let trusted = Trust::load_from(trust_file.clone())
            .unwrap()
            .trust(&root, &measures)
            .unwrap();
        fs::write(scripts.join("lib/inner.sh"), "echo 2\n").unwrap();
        let untrusted = Trust::load_from(trust_file)
            .unwrap()
            .untrusted(&root, &measures)
            .unwrap()
            .len();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            trusted[0].files,
            [
                ".workbench/measures/count.sh",
                ".workbench/measures/lib/inner.sh"
            ]
        );
        assert_eq!(untrusted, 1);
    }

    #[test]
    fn trust_is_per_repo_and_skips_built_ins() {
        let (a, b) = (repo("plugin-trust-a"), repo("plugin-trust-b"));
        let trust_file = a.join(".state/trusted");
        let mut measures = measures(&["grep -c a || true"]);
        measures.insert(
            "file_lines".to_string(),
            Measure {
                about: String::new(),
                command: config::Command::BuiltIn("file-lines"),
                paths: Vec::new(),
                ignore: Vec::new(),
                warn: 0,
                fail: 0,
            },
        );
        let mut trust = Trust::load_from(trust_file.clone()).unwrap();
        let added: Vec<_> = trust
            .trust(&a, &measures)
            .unwrap()
            .into_iter()
            .map(|trusted| trusted.name)
            .collect();
        let trust = Trust::load_from(trust_file).unwrap();
        let in_a = trust.untrusted(&a, &measures).unwrap();
        let in_b = trust.untrusted(&b, &measures).unwrap();
        fs::remove_dir_all(&a).unwrap();
        fs::remove_dir_all(&b).unwrap();

        assert_eq!(added, ["m0"]);
        assert!(in_a.is_empty());
        assert_eq!(in_b, [("m0", "grep -c a || true")]);
    }
}
