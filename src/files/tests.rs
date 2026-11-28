use super::*;
use std::fs;

fn repo(name: &str, config: Option<&str>, files: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("workbench-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".workbench")).unwrap();
    if let Some(config) = config {
        fs::write(dir.join(".workbench/config.toml"), config).unwrap();
    }
    for file in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    dir
}

fn walked(dir: &Path, check: Check) -> Vec<String> {
    let mut paths: Vec<String> = walk(dir, check)
        .unwrap()
        .map(|path| path.display().to_string())
        .collect();
    paths.sort();
    paths
}

#[test]
fn skips_paths_for_every_check_or_one() {
    let config = r#"
            [ignore]
            paths = ["vendored/**"]
            [measures]
            ignore = ["generated/**"]
            [tools]
            ignore = ["tooled/**"]
            [tools.dupes]
            ignore = ["cases/**"]
            [tools.layout]
            ignore = ["laid/**"]
        "#;
    let files = [
        "a.rs",
        "vendored/b.rs",
        "generated/c.rs",
        "cases/d.rs",
        "tooled/e.rs",
        "laid/f.rs",
    ];
    let dir = repo("scoped", Some(config), &files);
    let measures = walked(&dir, Check::Measures);
    let dupes = walked(&dir, Check::Dupes);
    let layout = walked(&dir, Check::Layout);
    let in_history = ignored(&dir, Check::Dupes)
        .unwrap()
        .matched("cases/d.rs", false)
        .is_ignore();
    fs::remove_dir_all(&dir).unwrap();

    assert_eq!(measures, ["a.rs", "cases/d.rs", "laid/f.rs", "tooled/e.rs"]);
    assert_eq!(dupes, ["a.rs", "generated/c.rs", "laid/f.rs"]);
    assert_eq!(layout, ["a.rs", "cases/d.rs", "generated/c.rs"]);
    assert!(in_history);
}

#[test]
fn sections_left_out_use_the_defaults() {
    let files = ["src/a.rs", "tests/b.rs"];
    for config in [None, Some("[ignore]\npaths = []\n")] {
        let dir = repo("defaults", config, &files);
        let measures = walked(&dir, Check::Measures);
        let dupes = walked(&dir, Check::Dupes);
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(measures, ["src/a.rs", "tests/b.rs"], "{config:?}");
        assert_eq!(dupes, ["src/a.rs"], "{config:?}");
    }
}

#[test]
fn a_section_replaces_its_defaults() {
    let dir = repo(
        "replaced",
        Some("[tools.dupes]\nignore = []\n"),
        &["tests/b.rs"],
    );
    let dupes = walked(&dir, Check::Dupes);
    fs::remove_dir_all(&dir).unwrap();

    assert_eq!(dupes, ["tests/b.rs"]);
}

#[test]
fn duplicate_detection_skips_tests_and_benchmarks_by_default() {
    let dir = repo("tests", None, &[]);
    let ignored = ignored(&dir, Check::Dupes).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let skipped = [
        "tests/a.rs",
        "crates/core/tests/b.rs",
        "benches/a.rs",
        "test/a_test.exs",
        "test/support/a.ex",
        "lib/a_test.exs",
        "src/a.test.ts",
        "src/b.spec.ts",
        "src/__tests__/a.ts",
        "src/tests/b.ts",
        "src/a.test.js",
        "test/b.js",
        "packages/bench/init.ts",
        "src/v3/benchmarks/datetime.ts",
        "src/a.bench.ts",
    ];
    let kept = [
        "src/a.rs",
        "lib/a.ex",
        "src/a.ts",
        "src/testing.ts",
        "src/bench_util.rs",
    ];
    for path in skipped {
        assert!(ignored.matched(path, false).is_ignore(), "{path} is a test");
    }
    for path in kept {
        assert!(!ignored.matched(path, false).is_ignore(), "{path} is code");
    }
}
