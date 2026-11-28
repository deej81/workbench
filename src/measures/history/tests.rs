use super::*;
use std::fs;
use std::process::Command;

use crate::git::commits;
use crate::measures::{Reading, Values};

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

fn add_and_commit_at(dir: &Path, time: i64) {
    run(dir, &["add", "."]);
    commit_at(dir, time);
}

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("workbench-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    run(&dir, &["init", "--quiet"]);
    dir
}

/// Reads every commit, then removes the repo.
fn read_all(dir: &Path, changes_since: i64) -> History {
    let mut history = History::open(dir, changes_since).unwrap();
    for commit in commits(dir).unwrap() {
        history.file_measures(&commit).unwrap();
    }
    fs::remove_dir_all(dir).unwrap();
    history
}

#[test]
fn counts_changes_from_window_start() {
    let dir = repo("changes");

    fs::write(dir.join("a.rs"), "1\n").unwrap();
    fs::write(dir.join("b.rs"), "1\n").unwrap();
    add_and_commit_at(&dir, 1000);

    fs::write(dir.join("a.rs"), "1\n2\n").unwrap();
    add_and_commit_at(&dir, 2000);

    fs::write(dir.join("a.rs"), "1\n2\n3\n").unwrap();
    fs::write(dir.join("c.rs"), "1\n").unwrap();
    add_and_commit_at(&dir, 3000);

    commit_at(&dir, 4000);

    let history = read_all(&dir, 2000);

    // b.rs only changed when it was added, before the window.
    let expected = HashMap::from([(PathBuf::from("a.rs"), 2), (PathBuf::from("c.rs"), 1)]);
    assert_eq!(history.changes(), &expected);
}

#[test]
fn restarts_changes_after_a_rewrite() {
    let dir = repo("rewrite");

    let numbered =
        |from: usize, to: usize| -> String { (from..to).map(|n| format!("{n}\n")).collect() };
    fs::write(dir.join("a.rs"), numbered(0, 10)).unwrap();
    add_and_commit_at(&dir, 1000);

    fs::write(dir.join("a.rs"), numbered(0, 9) + "changed\n").unwrap();
    add_and_commit_at(&dir, 2000);

    // Four of ten lines replaced is a rewrite.
    fs::write(dir.join("a.rs"), numbered(0, 6) + &numbered(100, 104)).unwrap();
    add_and_commit_at(&dir, 3000);

    fs::write(
        dir.join("a.rs"),
        numbered(0, 6) + &numbered(100, 103) + "end\n",
    )
    .unwrap();
    add_and_commit_at(&dir, 4000);

    let history = read_all(&dir, 0);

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
    add_and_commit_at(&dir, 1000);

    let history = read_all(&dir, 0);

    let versions = history.into_versions();
    let health = |path: &str| versions[Path::new(path)][0].health.clone().unwrap();
    assert_eq!(health("src/a.rs").score, Some(8.0));
    assert_eq!(health("lib/a.rs").score, Some(10.0));
    assert!(health("lib/a.rs").readings.is_empty());
}

#[test]
fn records_versions_only_when_a_file_changes() {
    let dir = repo("versions");

    fs::write(dir.join("a.rs"), "1\n").unwrap();
    fs::write(dir.join("b.rs"), "1\n").unwrap();
    add_and_commit_at(&dir, 1000);

    fs::write(dir.join("a.rs"), "1\n2\n").unwrap();
    add_and_commit_at(&dir, 2000);

    commit_at(&dir, 3000);

    run(&dir, &["rm", "--quiet", "b.rs"]);
    commit_at(&dir, 4000);

    // The same length with different content is still a new version.
    fs::write(dir.join("a.rs"), "1\n3\n").unwrap();
    fs::write(dir.join("b.rs"), "1\n2\n3\n").unwrap();
    add_and_commit_at(&dir, 5000);

    let history = read_all(&dir, 0);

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
