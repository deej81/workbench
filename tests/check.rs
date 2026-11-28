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
fn warns_of_a_new_untracked_copy() {
    let dir = repo("check-untracked");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "\
No problems introduced since HEAD.

Warning: duplicated code
  new       b.rs:1-13
  existing  a.rs:1-13
  differs in: total / weight, items / parcels, item / parcel, +3 more
  Reuse the existing code, or extract it so both can share it.
"
    );
}

#[test]
fn warns_of_a_copy_added_to_a_tracked_file() {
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
    assert_eq!(code, 0);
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
    assert_eq!(code, 0);
    assert!(
        out.starts_with("No problems introduced since HEAD~1.\n\nWarning: duplicated code\n"),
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
        out.contains("## Metrics (last 90 days, 1 commit)\n"),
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
    assert!(report.ends_with("+1 more\n"), "{report}");
    let (file, _) = run(&["file", "b.rs"]);
    assert!(
        file.contains("\n## 1 plugin error\n- measure locators on b.rs: "),
        "{file}"
    );
}

// Low limits keep the functions short: over warn above 3 lines, and over
// fail above 9.
const SHORT_FUNCTIONS: &str = r#"
[[measure]]
name = "function_lines"
about = "a"
command = "workbench measure function-lines"
warn = 3
fail = 9
"#;

/// A function `lines` long.
fn function(name: &str, lines: usize) -> String {
    format!("fn {name}() {{\n{}}}\n", "    a();\n".repeat(lines - 2))
}

fn health_repo(name: &str, files: &[(&str, String)]) -> PathBuf {
    let dir = repo(name);
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(dir.join(".workbench/config.toml"), SHORT_FUNCTIONS).unwrap();
    for (path, source) in files {
        fs::write(dir.join(path), source).unwrap();
    }
    commit_all(&dir);
    dir
}

#[test]
fn fails_a_function_taken_over_fail_and_leaves_untouched_ones() {
    let before = function("f", 4) + "\n" + &function("g", 8);
    let dir = health_repo("check-health-fail", &[("a.rs", before)]);
    fs::write(
        dir.join("a.rs"),
        function("f", 10) + "\n" + &function("g", 8),
    )
    .unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(
        (code, out.as_str()),
        (
            1,
            "\
1 problem introduced since HEAD

a.rs  health 8 -> 6
  Long function (fail)
    a.rs:1-10  f
    10 lines (fail 9), was 4
    Split it into steps that each have a name.
"
        )
    );
}

#[test]
fn warns_of_code_over_warn_or_made_worse_and_passes() {
    let dir = health_repo("check-health-warn", &[("a.rs", function("g", 8))]);
    fs::write(
        dir.join("a.rs"),
        function("g", 9) + "\n" + &function("h", 5),
    )
    .unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(
        (code, out.as_str()),
        (
            0,
            "\
No problems introduced since HEAD.

Warning: long function
  a.rs:1-9  g
  9 lines (warn 3), was 8

Warning: long function
  a.rs:11-15  h
  5 lines (warn 3)
"
        )
    );
}

#[test]
fn a_new_file_has_no_health_before() {
    let dir = health_repo("check-health-new", &[("a.rs", function("f", 3))]);
    fs::write(dir.join("b.rs"), function("f", 10)).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("\nb.rs  health 7.7\n"), "{out}");
    assert!(out.contains("    10 lines (fail 9)\n"), "{out}");
}

#[test]
fn a_plugin_error_stops_the_check() {
    let config = r#"
[[measure]]
name = "broken"
about = "a"
command = "echo many"
warn = 0
fail = 5
"#;
    let dir = repo("check-health-plugin");
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(dir.join(".workbench/config.toml"), config).unwrap();
    commit_all(&dir);
    fs::write(dir.join("a.rs"), TOTAL).unwrap();

    let workbench = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_workbench"))
            .args(args)
            .current_dir(&dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("XDG_STATE_HOME", dir.join(".state"))
            .output()
            .unwrap()
    };
    assert!(workbench(&["trust"]).status.success());
    let output = workbench(&["check"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("workbench: measure broken on a.rs: "),
        "{stderr}"
    );
}

// Minimal CI containers can have neither, and trust only matters for plugins.
#[test]
fn runs_without_a_home_when_there_are_no_plugins() {
    let dir = repo("no-home");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);

    for args in [&["report", "--text"][..], &["check"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
            .args(args)
            .current_dir(&dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("HOME")
            .env_remove("XDG_STATE_HOME")
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{args:?}: {stderr}");
    }
}

#[test]
fn a_moved_file_is_compared_with_where_it_was() {
    let dir = health_repo("check-health-moved", &[("a.rs", function("g", 8))]);
    git(&dir, &["mv", "a.rs", "b.rs"]);
    let edited = function("g", 8).replacen("    a();", "    b();", 1);
    fs::write(dir.join("b.rs"), edited).unwrap();
    let (code, out) = check(&dir, &[]);
    assert_eq!((code, out.as_str()), CLEAN);

    fs::write(dir.join("b.rs"), function("g", 9)).unwrap();
    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 0);
    assert!(
        out.contains("  b.rs:1-9  g\n  9 lines (warn 3), was 8\n"),
        "{out}"
    );
}

#[test]
fn validate_lists_every_failure_whether_changed_or_not() {
    let dir = health_repo(
        "validate-failures",
        &[("a.rs", function("f", 10) + "\n" + &function("g", 8))],
    );
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
            .arg("validate")
            .args(args)
            .current_dir(&dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
        )
    };
    let failure = "
a.rs  health 6
  Long function (fail)
    a.rs:1-10  f
    10 lines (fail 9)
    Split it into steps that each have a name.
";
    let (code, out) = run(&[]);
    assert_eq!((code, out), (1, format!("1 failure\n{failure}")));

    let warning = "
Warning: long function
  a.rs:12-19  g
  8 lines (warn 3)
";
    let (code, out) = run(&["--warn"]);
    assert_eq!(
        (code, out),
        (1, format!("1 failure, 1 warning\n{failure}{warning}"))
    );

    fs::write(dir.join("a.rs"), function("g", 3)).unwrap();
    assert_eq!(run(&[]), (0, "No failures.\n".to_string()));
    assert_eq!(
        run(&["--warn"]),
        (0, "No failures or warnings.\n".to_string())
    );
}

#[test]
fn tools_run_in_check_only_where_the_config_says() {
    let dir = repo("check-tools-off");
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(
        dir.join(".workbench/config.toml"),
        "[tools.dupes]\ncheck = false\n",
    )
    .unwrap();
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!((code, out.as_str()), CLEAN);
}

const ROLES: [&str; 5] = ["live", "view", "schema", "admin", "worker"];

/// `siblings` each with a file in every role, under `games/`.
fn games(dir: &Path, siblings: &[&str]) {
    for sibling in siblings {
        fs::create_dir_all(dir.join("games").join(sibling)).unwrap();
        for role in ROLES {
            let path = dir.join(format!("games/{sibling}/{sibling}_{role}.ex"));
            fs::write(path, format!("# {sibling} {role}\n")).unwrap();
        }
    }
}

#[test]
fn check_lists_layout_gaps_the_changes_made_once_turned_on() {
    let dir = repo("check-layout");
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(
        dir.join(".workbench/config.toml"),
        "[tools.layout]\ncheck = true\n",
    )
    .unwrap();
    games(&dir, &["alpha", "beta", "gamma", "delta"]);
    fs::remove_file(dir.join("games/delta/delta_worker.ex")).unwrap();
    commit_all(&dir);
    fs::remove_file(dir.join("games/gamma/gamma_admin.ex")).unwrap();

    let (code, out) = check(&dir, &[]);
    assert_eq!(code, 0);
    assert!(
        out.contains("Warning: features laid out unlike their siblings\n"),
        "{out}"
    );
    assert!(out.contains("_admin.ex  missing for gamma"), "{out}");
    assert!(!out.contains("worker"), "{out}");
}

#[test]
fn validate_warns_of_every_duplicate() {
    let dir = repo("validate-dupes");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    commit_all(&dir);

    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["validate", "--warn"])
        .current_dir(&dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "\
0 failures, 1 warning

Warning: duplicated code
  a.rs:1-13
  b.rs:1-13
  differs in: total / weight, items / parcels, item / parcel, +3 more
  Extract one shared version instead of repeating the code.
"
    );
}
