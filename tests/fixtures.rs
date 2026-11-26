use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

fn run_on_fixture(name: &str, args: &[&str]) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    assert!(dir.exists(), "missing fixture {name}, run `just fixtures`");
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(args)
        .current_dir(&dir)
        .output()
        .expect("failed to run workbench");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("output is not UTF-8")
}

#[test]
fn ripgrep() {
    insta::assert_snapshot!(run_on_fixture("ripgrep", &[]));
}

#[test]
fn zod() {
    insta::assert_snapshot!(run_on_fixture("zod", &[]));
}

#[test]
fn plug() {
    insta::assert_snapshot!(run_on_fixture("plug", &[]));
}

#[test]
fn ripgrep_dupes() {
    insta::assert_snapshot!(run_on_fixture("ripgrep", &["dupes"]));
}

#[test]
fn zod_dupes() {
    insta::assert_snapshot!(run_on_fixture("zod", &["dupes"]));
}

#[test]
fn plug_dupes() {
    insta::assert_snapshot!(run_on_fixture("plug", &["dupes"]));
}

#[test]
fn ripgrep_report_text() {
    insta::assert_snapshot!(run_on_fixture("ripgrep", &["report", "--text"]));
}

#[test]
fn zod_report_text() {
    insta::assert_snapshot!(run_on_fixture("zod", &["report", "--text"]));
}

#[test]
fn plug_report_text() {
    insta::assert_snapshot!(run_on_fixture("plug", &["report", "--text"]));
}

#[test]
fn ripgrep_file() {
    insta::assert_snapshot!(run_on_fixture(
        "ripgrep",
        &["file", "crates/printer/src/standard.rs"]
    ));
}

#[test]
fn zod_file() {
    insta::assert_snapshot!(run_on_fixture(
        "zod",
        &["file", "packages/zod/src/v4/core/schemas.ts"]
    ));
}

#[test]
fn plug_file_from_a_subdirectory() {
    insta::assert_snapshot!(run_on_fixture("plug/lib", &["file", "plug/conn.ex"]));
}

#[test]
fn report_writes_file_pages_for_every_link() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/plug");
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plug-report");
    let _ = fs::remove_dir_all(&out_dir);
    let out = out_dir.join("report.html");
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(["report", "--out"])
        .arg(&out)
        .current_dir(&dir)
        .output()
        .expect("failed to run workbench");
    assert!(output.status.success());

    let report = fs::read_to_string(&out).expect("report was not written");
    assert!(report.contains("<svg"));
    assert!(report.contains("<summary>Show code</summary>"));
    let mut pages = BTreeSet::new();
    for href in hrefs(&report) {
        let page = out_dir.join(percent_decode(href));
        assert!(page.exists(), "report links to missing {href}");
        pages.insert(page);
    }
    assert!(pages.contains(&out_dir.join("report-files/lib/plug/conn.ex.html")));
    for page in &pages {
        let html = fs::read_to_string(page).unwrap();
        assert!(html.contains("<svg"), "{} has no chart", page.display());
        for href in hrefs(&html) {
            let target = page.parent().unwrap().join(percent_decode(href));
            assert!(
                target.exists(),
                "{} links to missing {href}",
                page.display()
            );
        }
    }
}

#[test]
fn report_replaces_stale_pages_but_not_unrelated_directories() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/plug");
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plug-stale");
    let _ = fs::remove_dir_all(&out_dir);
    let out = out_dir.join("report.html");
    let report = || {
        Command::new(env!("CARGO_BIN_EXE_workbench"))
            .args(["report", "--out"])
            .arg(&out)
            .current_dir(&dir)
            .output()
            .expect("failed to run workbench")
    };

    let unrelated = out_dir.join("report-files/notes.txt");
    fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
    fs::write(&unrelated, "mine").unwrap();
    let output = report();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("wasn't created by workbench"));
    assert_eq!(fs::read_to_string(&unrelated).unwrap(), "mine");

    fs::remove_dir_all(out_dir.join("report-files")).unwrap();
    assert!(report().status.success());
    let stale = out_dir.join("report-files/lib/gone.ex.html");
    fs::write(&stale, "old").unwrap();
    assert!(report().status.success());
    assert!(!stale.exists());
    assert!(out_dir.join("report-files/lib/plug/conn.ex.html").exists());
}

#[test]
fn reports_in_one_directory_keep_their_own_pages() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/plug");
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plug-two-reports");
    let _ = fs::remove_dir_all(&out_dir);
    for name in ["a.html", "b.html"] {
        let status = Command::new(env!("CARGO_BIN_EXE_workbench"))
            .args(["report", "--out"])
            .arg(out_dir.join(name))
            .current_dir(&dir)
            .status()
            .expect("failed to run workbench");
        assert!(status.success());
    }
    for (report, pages) in [("a.html", "a-files"), ("b.html", "b-files")] {
        let html = fs::read_to_string(out_dir.join(report)).unwrap();
        assert!(html.contains(&format!("href=\"{pages}/lib/plug/conn.ex.html\"")));
        assert!(out_dir.join(pages).join("lib/plug/conn.ex.html").exists());
    }
}

fn hrefs(html: &str) -> impl Iterator<Item = &str> {
    html.split("href=\"")
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
}

fn percent_decode(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut decoded = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            decoded.push(u8::from_str_radix(&url[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).unwrap()
}
