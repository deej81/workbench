use std::fs;
use std::process::Command;

mod common;

use common::{commit_all, git, renamed, repo, TOTAL};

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
fn report_metrics_run_from_the_start_of_the_hotspot_window() {
    let dir = repo("report-metrics-window");
    let day = 24 * 60 * 60;
    let commit_at = |time: i64| {
        git(&dir, &["add", "-A"]);
        let status = Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_COMMITTER_DATE", format!("@{time} +0000"))
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(["commit", "--quiet", "-m", "change"])
            .status()
            .unwrap();
        assert!(status.success());
    };
    // A prototype in another language, gone before the window starts.
    fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
    fs::write(
        dir.join("old.ts"),
        "const a = 1;\nconst b = 2;\nconst c = 3;\n",
    )
    .unwrap();
    commit_at(1_000 * day);
    fs::remove_file(dir.join("old.ts")).unwrap();
    fs::write(dir.join("a.rs"), "fn a() {}\nfn b() {}\n").unwrap();
    commit_at(1_010 * day);
    fs::write(
        dir.join("a.rs"),
        "fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\n",
    )
    .unwrap();
    commit_at(1_200 * day);

    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["report", "--text"])
        .current_dir(&dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(output.status.success());
    let out = String::from_utf8(output.stdout).unwrap();
    assert!(
        out.contains("## Statistics (last 90 days, 1 commit; no limits apply)\n"),
        "{out}"
    );
    assert!(out.contains("files             1 → 1\n"), "{out}");
    assert!(out.contains("max lines         2 → 4\n"), "{out}");
    assert!(!out.contains("TypeScript"), "{out}");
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
    // Straight after the status, so a broken measure is seen before what it skews.
    assert!(report.contains("+1 more\n\n## Debt\n"), "{report}");
    let (file, _) = run(&["file", "b.rs"]);
    assert!(
        file.contains("\n## 1 plugin error\n- measure locators on b.rs: "),
        "{file}"
    );
}
