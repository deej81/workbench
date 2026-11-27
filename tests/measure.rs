use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = "\
fn total(items: &[Item]) -> u32 {
    items.iter().map(|item| {
        if item.active { item.price } else { 0 }
    }).sum()
}

fn zero() -> u32 {
    0
}
";

const PLUGINS: &str = r#"
[[measure]]
name = "items"
about = "a"
command = "grep -c item || true"
warn = 0
fail = 5

[[measure]]
name = "broken"
about = "a"
command = "echo many"
warn = 0
fail = 5

[[measure]]
name = "function_lines"
about = "a"
command = "workbench measure function-lines"
warn = 40
fail = 80
"#;

fn repo(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("measure-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join(".workbench/config.toml"), PLUGINS).unwrap();
    fs::write(dir.join("src/total.rs"), SOURCE).unwrap();
    dir
}

/// Run from `src`, with trust recorded inside the repo rather than the user's.
fn workbench(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(args)
        .current_dir(dir.join("src"))
        .env("XDG_STATE_HOME", dir.join(".state"))
        .output()
        .expect("failed to run workbench");
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn ok(stdout: &str) -> (i32, String, String) {
    (0, stdout.to_string(), String::new())
}

#[test]
fn prints_a_value_per_function_or_per_file() {
    let dir = repo("built-in");
    let measure = |name| workbench(&dir, &["measure", name, "total.rs"]);
    let lengths = "total 1-5 3\n(anonymous) 2-4 3\nzero 7-9 3\n";
    assert_eq!(measure("function-lines"), ok(lengths));
    assert_eq!(measure("function_lines"), ok(lengths));
    assert_eq!(
        measure("nesting-depth"),
        ok("total 1-5 2\n(anonymous) 2-4 1\nzero 7-9 0\n")
    );
    assert_eq!(measure("file-lines"), ok("9\n"));
}

#[test]
fn runs_a_plugin_by_its_name_once_trusted() {
    let dir = repo("plugin");
    let (code, stdout, stderr) = workbench(&dir, &["measure", "items", "total.rs"]);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(
        stderr.contains("aren't trusted here:\n  items: grep -c item || true\n"),
        "{stderr}"
    );

    assert_eq!(workbench(&dir, &["trust"]).0, 0);
    assert_eq!(
        workbench(&dir, &["measure", "items", "total.rs"]),
        ok("3\n")
    );
    let (code, stdout, stderr) = workbench(&dir, &["measure", "broken", "total.rs"]);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(
        stderr.starts_with("workbench: measure broken on src/total.rs: "),
        "{stderr}"
    );
}

#[test]
fn unknown_measures_list_the_ones_there_are() {
    let dir = repo("unknown");
    let (code, stdout, stderr) = workbench(&dir, &["measure", "lines", "total.rs"]);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert_eq!(
        stderr,
        "workbench: there's no measure lines. Built in: function-lines, nesting-depth, \
         file-lines. In .workbench/config.toml: broken, function_lines, items\n"
    );
}
