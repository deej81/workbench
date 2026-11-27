use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOTAL: &str = "\
fn total(items: &[Item]) -> u32 {
    let mut sum = 0;
    for item in items {
        if item.active {
            sum += item.price * item.quantity;
        }
    }
    if sum > 100 {
        log(\"discount applied\");
        sum -= 10;
    }
    sum
}
";

fn renamed() -> String {
    TOTAL.replace("total", "weight").replace("item", "parcel")
}

fn repo(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "--quiet"]);
    dir
}

fn git(dir: &Path, args: &[&str]) {
    // The user's global config may sign commits, which is slow or prompts.
    let status = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success());
}

fn commit_all(dir: &Path) {
    git(dir, &["add", "."]);
    git(dir, &["commit", "--quiet", "-m", "change"]);
}

fn check(dir: &Path, args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("failed to run workbench");
    let stdout = String::from_utf8(output.stdout).expect("output is not UTF-8");
    (output.status.code().unwrap(), stdout)
}

const CLEAN: (i32, &str) = (0, "No problems introduced since HEAD.\n");

#[test]
fn clean_tree_reports_nothing() {
    let dir = repo("check-clean");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);

    let (code, out) = check(&dir, &[]);
    assert_eq!((code, out.as_str()), CLEAN);
}

#[test]
fn reports_a_new_untracked_copy() {
    let dir = repo("check-untracked");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "\
1 problem introduced since HEAD

Duplicated code
  new       b.rs:1-13
  existing  a.rs:1-13
  differs in: total / weight, items / parcels, item / parcel, +3 more
  Reuse the existing code, or extract it so both can share it.
"
    );
}

#[test]
fn reports_a_copy_added_to_a_tracked_file() {
    let dir = repo("check-modified");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    fs::write(dir.join("b.rs"), "fn other() {}\n").unwrap();
    commit_all(&dir);
    fs::write(
        dir.join("b.rs"),
        format!("fn other() {{}}\n\n{}", renamed()),
    )
    .unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 1);
    assert!(
        out.contains("  new       b.rs:3-15\n  existing  a.rs:1-13\n"),
        "{out}"
    );
}

#[test]
fn ignores_edits_inside_existing_copies() {
    let dir = repo("check-existing");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed().replace("100", "250")).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!((code, out.as_str()), CLEAN);
}

#[test]
fn compares_against_an_earlier_base() {
    let dir = repo("check-base");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    commit_all(&dir);

    let (code, out) = check(&dir, &[]);
    assert_eq!((code, out.as_str()), CLEAN);

    let (code, out) = check(&dir, &["--base", "HEAD~1"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with("1 problem introduced since HEAD~1\n"),
        "{out}"
    );
    assert!(out.contains("  new       b.rs:1-13\n"), "{out}");

    let (code, out) = check(&dir, &["--base", "no-such-rev"]);
    assert_eq!((code, out.as_str()), (2, ""));
}

#[test]
fn help_lists_the_options() {
    let dir = repo("check-help");
    for flag in ["--help", "-h"] {
        let (code, out) = check(&dir, &[flag]);
        assert_eq!(code, 0);
        assert!(out.contains("--base REV"), "{out}");
    }
}

// Lives here for the temp-repo helpers; it's about the report, not `check`.
#[test]
fn report_gives_uncommitted_copies_a_page() {
    let dir = repo("report-uncommitted");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();

    let out = dir.join("out/report.html");
    let status = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["report", "--out"])
        .arg(&out)
        .current_dir(&dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap();
    assert!(status.success());

    let report = fs::read_to_string(&out).unwrap();
    assert!(report.contains("href=\"report-files/b.rs.html\""));
    let page = fs::read_to_string(dir.join("out/report-files/b.rs.html")).unwrap();
    assert!(page.contains("Not committed yet"));
    assert!(!page.contains("<svg"));
    assert!(page.contains("href=\"../report-files/a.rs.html\""));
}

#[test]
fn report_help_lists_the_options() {
    let dir = repo("report-help");
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["report", "--help"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(output.status.success());
    let out = String::from_utf8(output.stdout).unwrap();
    assert!(
        out.contains("--out PATH") && out.contains("--text"),
        "{out}"
    );
}

#[test]
fn report_lists_measures_that_failed_and_carries_on() {
    let dir = repo("report-plugin-errors");
    let config = r#"
[[measure]]
name = "locators"
about = "Hides dependencies."
command = "scripts/count ServiceLocator"
warn = 0
fail = 5
"#;
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(dir.join(".workbench/config.toml"), config).unwrap();
    for name in ["a", "b", "c", "d"] {
        fs::write(dir.join(format!("{name}.rs")), TOTAL).unwrap();
    }
    commit_all(&dir);

    // Trust is recorded under the state directory, kept apart from the user's.
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
            .args(args)
            .current_dir(&dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("XDG_STATE_HOME", dir.join(".state"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (report, notice) = run(&["report", "--text"]);
    assert!(!report.contains("plugin error"), "{report}");
    assert!(
        notice.contains("aren't trusted here:\n  locators: scripts/count ServiceLocator\n"),
        "{notice}"
    );

    run(&["trust"]);
    let (report, notice) = run(&["report", "--text"]);
    assert_eq!(notice, "");
    assert!(
        report.contains("\n## 4 plugin errors\n- measure locators on a.rs: "),
        "{report}"
    );
    assert!(report.ends_with("+1 more\n"), "{report}");
    let (file, _) = run(&["file", "b.rs"]);
    assert!(
        file.contains("\n## 1 plugin error\n- measure locators on b.rs: "),
        "{file}"
    );
}
