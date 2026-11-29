use super::*;
use crate::config::{self, Measure};
use std::collections::BTreeMap;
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
                warn_cost: 1,
                fail_cost: 3,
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
            warn_cost: 1,
            fail_cost: 3,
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
