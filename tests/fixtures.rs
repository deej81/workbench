use std::path::Path;
use std::process::Command;

fn run_on_fixture(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    assert!(dir.exists(), "missing fixture {name}, run `just fixtures`");
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .current_dir(&dir)
        .output()
        .expect("failed to run workbench");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("output is not UTF-8")
}

#[test]
fn ripgrep() {
    insta::assert_snapshot!(run_on_fixture("ripgrep"));
}

#[test]
fn zod() {
    insta::assert_snapshot!(run_on_fixture("zod"));
}

#[test]
fn plug() {
    insta::assert_snapshot!(run_on_fixture("plug"));
}

#[test]
fn report() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/plug");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plug-report.html");
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["report", "--out"])
        .arg(&out)
        .current_dir(&dir)
        .output()
        .expect("failed to run workbench");
    assert!(output.status.success());
    let html = std::fs::read_to_string(&out).expect("report was not written");
    assert!(html.contains("<svg"));
}
