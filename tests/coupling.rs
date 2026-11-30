use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// Shared by the test files, and this one doesn't use all of it.
#[allow(dead_code)]
mod common;

use common::{commit_all, repo};

fn workbench(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// A commit changing each of `files`, appending a line to it.
fn change(dir: &Path, files: &[&str]) {
    for file in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = fs::read_to_string(&path).unwrap_or_default();
        fs::write(path, format!("{text}change\n")).unwrap();
    }
    commit_all(dir);
}

/// `src/billing.rs` and `src/orders.rs` changed with `web/invoice.ts` five times.
fn coupled(name: &str, config: &str) -> PathBuf {
    let dir = repo(name);
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::write(dir.join(".workbench/config.toml"), config).unwrap();
    for _ in 0..5 {
        change(&dir, &["src/billing.rs", "src/orders.rs", "web/invoice.ts"]);
    }
    dir
}

const FOUND: &str = "\
Files apart that changed together in the last 90 days
(commits together, and their share of the less-changed side's; a directory stands for the files listed with it, each with its commits together)
";

#[test]
fn lists_files_apart_that_change_together() {
    let dir = coupled("coupling-list", "");
    let out = workbench(&dir, &["coupling"]);
    let lines: Vec<&str> = out.lines().skip(2).collect();
    assert!(out.starts_with(FOUND), "{out}");
    assert_eq!(lines.len(), 1, "{out}");
    assert!(
        lines[0].starts_with(
            "- web/invoice.ts (5 commits) and src/ (5; billing.rs 5, orders.rs 5): 5 together, 100%  coupling-"
        ),
        "{out}"
    );
}

#[test]
fn ignored_paths_are_left_out() {
    for config in [
        "[ignore]\npaths = [\"web/**\"]\n",
        "[tools]\nignore = [\"web/**\"]\n",
        "[tools.coupling]\nignore = [\"web/**\"]\n",
    ] {
        let dir = coupled("coupling-ignored", config);
        assert_eq!(
            workbench(&dir, &["coupling"]),
            "No files apart changed together in 5 or more commits in the last 90 days.\n",
            "{config}"
        );
    }
}

#[test]
fn a_reviewed_pair_is_left_out_until_its_coupling_moves() {
    let dir = coupled(
        "coupling-review",
        "[tools.coupling]\nignore = [\"src/orders.rs\"]\n",
    );
    let out = workbench(&dir, &["coupling"]);
    let id = out.split_whitespace().last().unwrap();
    assert!(id.starts_with("coupling-"), "{out}");
    workbench(&dir, &["review", id, "--reason", "Invoices show billing."]);
    assert!(workbench(&dir, &["coupling"]).starts_with("No files"));

    // 5 of 6 is 83%, nearer 75% than 100%.
    change(&dir, &["src/billing.rs"]);
    change(&dir, &["web/invoice.ts"]);
    assert_eq!(
        workbench(&dir, &["coupling"]),
        format!(
            "{FOUND}- src/billing.rs (6 commits) and web/invoice.ts (6): 5 together, 83%  {id}\n  previously reviewed: \"Invoices show billing.\", since changed\n"
        )
    );
}

#[test]
fn a_file_coupled_with_files_of_a_directory_is_listed_and_reviewed_with_it() {
    let dir = repo("coupling-group");
    for _ in 0..3 {
        change(&dir, &["src/billing.rs", "web/invoice.ts"]);
        change(&dir, &["src/billing.rs", "web/receipt.ts"]);
    }
    let out = workbench(&dir, &["coupling"]);
    assert!(
        out.starts_with(&format!(
            "{FOUND}- src/billing.rs (6 commits) and web/ (6; invoice.ts 3, receipt.ts 3): 6 together, 100%  coupling-"
        )),
        "{out}"
    );
    let id = out.split_whitespace().last().unwrap();
    workbench(&dir, &["review", id, "--reason", "Bills show billing."]);
    assert!(workbench(&dir, &["coupling"]).starts_with("No files"));

    // 6 of 7 is 85%, nearer 75% than 100%.
    for files in [["src/billing.rs"], ["web/invoice.ts"], ["web/receipt.ts"]] {
        change(&dir, &files);
    }
    assert_eq!(
        workbench(&dir, &["coupling"]),
        format!(
            "{FOUND}- src/billing.rs (7 commits) and web/ (8; invoice.ts 3, receipt.ts 3): 6 together, 85%  {id}\n  previously reviewed: \"Bills show billing.\", since changed\n"
        )
    );
}

#[test]
fn check_lists_coupling_of_the_files_it_touches_once_turned_on() {
    let config = "[tools.coupling]\ncheck = true\nignore = [\"src/orders.rs\"]\n";
    let dir = coupled("coupling-check", config);
    fs::write(dir.join("src/other.rs"), "").unwrap();
    assert_eq!(
        workbench(&dir, &["check"]),
        "No failures introduced since HEAD.\n"
    );

    fs::write(dir.join("web/invoice.ts"), "rewritten\n").unwrap();
    let out = workbench(&dir, &["check"]);
    assert!(
        out.contains("\nWarning: possible coupling\n  - src/billing.rs"),
        "{out}"
    );
    assert!(
        out.contains("If these hold one concept that belongs together"),
        "{out}"
    );
}

#[test]
fn validate_warns_of_coupling_and_of_reviews_matching_none() {
    let dir = coupled("coupling-validate", "[tools.coupling]\ncheck = true\n");
    let out = workbench(&dir, &["validate", "--warn"]);
    assert!(out.starts_with("0 failures, 1 warning\n"), "{out}");
    assert!(out.contains("\nWarning: possible coupling\n"), "{out}");

    let id = out
        .split_whitespace()
        .find(|word| word.starts_with("coupling-"))
        .unwrap();
    workbench(&dir, &["review", id, "--reason", "Invoices show billing."]);
    fs::write(
        dir.join(".workbench/config.toml"),
        "[tools.coupling]\ncheck = true\nignore = [\"web/**\"]\n",
    )
    .unwrap();
    let out = workbench(&dir, &["validate", "--warn"]);
    assert!(
        out.contains("\nWarning: stale review\n  tool = \"coupling\"\n"),
        "{out}"
    );
}
