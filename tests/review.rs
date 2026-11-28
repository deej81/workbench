use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

use common::{commit_all, renamed, repo, TOTAL};

/// The duplicate of `total` in `a.rs` and `weight` in `b.rs`.
const ID: &str = "dupes-7a86";

fn workbench(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn validate(dir: &Path) -> String {
    workbench(dir, &["validate", "--warn"]).1
}

/// A repo with a duplicate, reviewed as fine.
fn reviewed(name: &str) -> PathBuf {
    let dir = repo(name);
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    commit_all(&dir);
    let (code, out, _) = workbench(&dir, &["review", ID, "--reason", "Priced \"apart\"."]);
    assert_eq!(
        (code, out.as_str()),
        (
            0,
            "Recorded dupes-7a86 as reviewed in .workbench/reviewed.toml.\n"
        )
    );
    dir
}

#[test]
fn a_review_is_recorded_with_its_reason() {
    let dir = reviewed("review-recorded");
    let file = fs::read_to_string(dir.join(".workbench/reviewed.toml")).unwrap();
    let entry = &file[file.find("[[reviewed]]").unwrap()..];
    let state = entry.lines().find(|l| l.starts_with("state = ")).unwrap();
    assert_eq!(
        entry,
        format!(
            "\
[[reviewed]]
tool = \"dupes\"
copies = [\"a.rs: total\", \"b.rs: weight\"]
{state}
reason = \"Priced \\\"apart\\\".\"
"
        )
    );
}

#[test]
fn a_reviewed_duplicate_is_left_out_until_it_changes() {
    let dir = reviewed("review-left-out");
    assert_eq!(validate(&dir), "No failures or warnings.\n");
    assert_eq!(workbench(&dir, &["dupes"]).1, "No duplicated code found.\n");

    let moved = format!("fn other() {{}}\n\n{}", renamed());
    fs::write(dir.join("b.rs"), &moved).unwrap();
    assert_eq!(validate(&dir), "No failures or warnings.\n");

    fs::write(dir.join("b.rs"), moved.replace("sum -= 10", "sum -= 20")).unwrap();
    let out = validate(&dir);
    assert!(
        out.contains("Warning: possible duplicate  dupes-7a86\n"),
        "{out}"
    );
    assert!(
        out.contains("  previously reviewed: \"Priced \\\"apart\\\".\", since changed\n"),
        "{out}"
    );
}

#[test]
fn check_leaves_out_a_reviewed_copy() {
    let dir = repo("review-check");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    commit_all(&dir);
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    workbench(&dir, &["review", ID, "--reason", "Priced apart."]);

    let (code, out, _) = workbench(&dir, &["check"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "No problems introduced since HEAD.\n")
    );
}

#[test]
fn a_review_matching_nothing_is_stale() {
    let dir = reviewed("review-stale");
    fs::remove_file(dir.join("b.rs")).unwrap();
    assert_eq!(
        validate(&dir),
        "\
0 failures, 1 warning

Warning: stale review
  tool = \"dupes\"
  copies = [\"a.rs: total\", \"b.rs: weight\"]
  reason = \"Priced \\\"apart\\\".\"
  It matches nothing found now, so it can be removed from .workbench/reviewed.toml.
"
    );
}

#[test]
fn reviewing_again_replaces_the_review() {
    let dir = reviewed("review-again");
    fs::write(
        dir.join("b.rs"),
        renamed().replace("sum -= 10", "sum -= 20"),
    )
    .unwrap();
    workbench(&dir, &["review", ID, "--reason", "Still priced apart."]);

    let file = fs::read_to_string(dir.join(".workbench/reviewed.toml")).unwrap();
    assert_eq!(file.matches("[[reviewed]]").count(), 1, "{file}");
    assert!(
        file.contains("reason = \"Still priced apart.\"\n"),
        "{file}"
    );
    assert_eq!(validate(&dir), "No failures or warnings.\n");
}

#[test]
fn a_review_needs_a_reason_and_a_finding() {
    let dir = repo("review-refused");
    fs::write(dir.join("a.rs"), TOTAL).unwrap();
    fs::write(dir.join("b.rs"), renamed()).unwrap();
    commit_all(&dir);

    assert_eq!(workbench(&dir, &["review", ID]).0, 1);
    let (code, _, err) = workbench(&dir, &["review", ID, "--reason", " "]);
    assert_eq!(
        (code, err.as_str()),
        (1, "workbench: a review needs a --reason\n")
    );
    let (code, _, err) = workbench(&dir, &["review", "dupes-0000", "--reason", "Fine."]);
    assert_eq!(code, 1);
    assert!(err.contains("no finding has the id dupes-0000"), "{err}");
    assert!(!dir.join(".workbench/reviewed.toml").exists());
}

// A fix that missed a copy shows the copies had to stay in step after all.
#[test]
fn a_fix_that_missed_a_reviewed_copy_brings_it_back() {
    let dir = reviewed("review-fixed");
    let fixed = TOTAL.replace("discount applied", "discount given");
    fs::write(dir.join("a.rs"), fixed).unwrap();
    // Fixes only count once every copy existed, so this one is dated later.
    let status = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", "@4102444800 +0000")
        .arg("-C")
        .arg(&dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["commit", "--quiet", "-am", "Fix the discount message"])
        .status()
        .unwrap();
    assert!(status.success());
    workbench(&dir, &["review", ID, "--reason", "Priced apart."]);

    let (_, out, _) = workbench(&dir, &["dupes"]);
    assert!(out.contains("fix missed copies: "), "{out}");
    assert!(
        out.contains("    previously reviewed: \"Priced apart.\", but a fix missed copies\n"),
        "{out}"
    );
    assert!(validate(&dir).contains("but a fix missed copies"));
}
