use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::overrides::{Override, OverrideBuilder};
use ignore::WalkBuilder;
use tree_sitter::Parser;

use crate::config;
use crate::language;

const TAB_WIDTH: usize = 4;

// Files nobody writes by hand. They're often huge and drown out the code people do write.
// Directory patterns use `/**` because history matching checks each file path on its own.
const IGNORED: &[&str] = &[
    // Lockfiles
    "*.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    // Vendored and minified code
    "**/vendor/**",
    "*.min.js",
    "*.min.css",
    "*.map",
    // Data and design assets
    "*.csv",
    "*.svg",
];

/// The checks that can skip paths of their own.
#[derive(Clone, Copy)]
pub enum Check {
    Metrics,
    Dupes,
}

impl Check {
    fn section(self) -> &'static str {
        match self {
            Check::Metrics => "metrics",
            Check::Dupes => "dupes",
        }
    }
}

pub fn ignored(root: &Path, check: Check) -> io::Result<Override> {
    let mut overrides = OverrideBuilder::new(root);
    // The repo's own lists, in `.workbench/config.toml` rather than a `.ignore`
    // file, which would hide them from ripgrep too.
    for pattern in IGNORED {
        overrides
            .add(&format!("!{pattern}"))
            .expect("built-in patterns are valid globs");
    }
    for pattern in config::ignored(root, check.section())? {
        overrides.add(&format!("!{pattern}")).map_err(|err| {
            // The error would show the `!` added above, which isn't in the file.
            let reason = match err {
                ignore::Error::Glob { err, .. } => err,
                err => err.to_string(),
            };
            config::in_file(format!("invalid pattern {pattern:?}: {reason}"))
        })?;
    }
    overrides.build().map_err(config::in_file)
}

/// Paths, relative to `root`, of the working tree files worth analysing.
pub fn walk(root: &Path, check: Check) -> io::Result<impl Iterator<Item = PathBuf> + '_> {
    Ok(WalkBuilder::new(root)
        .overrides(ignored(root, check)?)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(move |entry| Some(entry.path().strip_prefix(root).ok()?.to_path_buf())))
}

/// What workbench measures in each file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measures {
    pub lines: usize,
    pub complexity: usize,
    /// In lines, 0 where the file has no functions and `None` where its
    /// language has no parser.
    pub longest_function: Option<usize>,
}

pub fn measure(path: &Path, bytes: &[u8]) -> Option<Measures> {
    Some(Measures {
        lines: line_count(bytes)?,
        complexity: complexity(bytes),
        longest_function: longest_function(path, bytes),
    })
}

pub fn file_measures(root: &Path) -> io::Result<Vec<(PathBuf, Measures)>> {
    Ok(walk(root, Check::Metrics)?
        .filter_map(|path| {
            let measures = measure(&path, &fs::read(root.join(&path)).ok()?)?;
            Some((path, measures))
        })
        .collect())
}

pub fn line_count(bytes: &[u8]) -> Option<usize> {
    // Binary files have no meaningful line count and would skew the stats.
    if bytes.contains(&0) {
        return None;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    let unterminated_last_line = bytes.last().is_some_and(|&b| b != b'\n');
    Some(newlines + usize::from(unterminated_last_line))
}

/// Total indentation in levels, following Tornhill: it grows with both nesting
/// and length, and needs no parser, so it works for every language.
fn complexity(bytes: &[u8]) -> usize {
    let widths: Vec<usize> = bytes
        .split(|&b| b == b'\n')
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .map(|line| {
            line.iter()
                .take_while(|&&b| b == b' ' || b == b'\t')
                .map(|&b| if b == b'\t' { TAB_WIDTH } else { 1 })
                .sum()
        })
        .collect();
    // A level is the file's most common step inwards, so files indented by two
    // spaces score the same as those indented by four. Taking the smallest step
    // instead would let one-space alignment, like ` * ` in block comments, set it.
    let mut steps: HashMap<usize, usize> = HashMap::new();
    for pair in widths.windows(2) {
        if pair[1] > pair[0] {
            *steps.entry(pair[1] - pair[0]).or_default() += 1;
        }
    }
    let Some((level, _)) = steps
        .into_iter()
        .max_by_key(|&(step, count)| (count, Reverse(step)))
    else {
        return 0;
    };
    widths.iter().map(|width| width / level).sum()
}

fn longest_function(path: &Path, bytes: &[u8]) -> Option<usize> {
    let lang = language::for_path(path)?;
    let grammar = lang.grammar(path)?;
    let mut parser = Parser::new();
    parser
        .set_language(&grammar)
        .expect("grammar is compatible with the tree-sitter version");
    let tree = parser.parse(bytes, None)?;
    let mut longest = 0;
    let mut cursor = tree.walk();
    // Iterative, because recursing would overflow the stack on deeply nested code.
    loop {
        let node = cursor.node();
        if lang.is_function(node, bytes) {
            let lines = node.end_position().row - node.start_position().row + 1;
            longest = longest.max(lines);
        }
        if cursor.goto_first_child() || cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() {
                return Some(longest);
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

pub fn sort_longest_first(files: &mut [(PathBuf, Measures)]) {
    // Ties are broken by path because walk order varies between filesystems.
    files.sort_by(|(a_path, a), (b_path, b)| b.lines.cmp(&a.lines).then(a_path.cmp(b_path)));
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn complexity_counts_indentation_levels() {
        let two_spaces = "fn a() {\n  if b {\n    c();\n\n  }\n}\n";
        let tabs = "fn a() {\n\tif b {\n\t\tc();\n\t}\n}\n";
        // The block comment's one-space steps don't outnumber the code's.
        let commented = "/**\n * a\n */\nfn a() {\n    if b {\n        c();\n    }\n}\n";
        assert_eq!(complexity(two_spaces.as_bytes()), 4);
        assert_eq!(complexity(tabs.as_bytes()), 4);
        assert_eq!(complexity(commented.as_bytes()), 4);
        assert_eq!(complexity(b"a\nb\n"), 0);
    }

    #[test]
    fn longest_function_spans_its_lines() {
        let rust = "fn a() {}\n\nfn b() {\n    c();\n}\n";
        let elixir =
            "defmodule A do\n  def a(x) when x > 0 do\n    x\n  end\n\n  def a(_), do: 0\nend\n";
        assert_eq!(
            longest_function(Path::new("a.rs"), rust.as_bytes()),
            Some(3)
        );
        assert_eq!(
            longest_function(Path::new("a.ex"), elixir.as_bytes()),
            Some(3)
        );
        assert_eq!(longest_function(Path::new("a.md"), b"# fn a() {}\n"), None);
    }

    #[test]
    fn skips_paths_for_every_check_or_one() {
        let config = r#"
            [ignore]
            paths = ["vendored/**"]
            [metrics]
            ignore = ["generated/**"]
            [dupes]
            ignore = ["cases/**"]
        "#;
        let files = ["a.rs", "vendored/b.rs", "generated/c.rs", "cases/d.rs"];
        let dir = repo("scoped", Some(config), &files);
        let metrics = walked(&dir, Check::Metrics);
        let dupes = walked(&dir, Check::Dupes);
        let in_history = ignored(&dir, Check::Dupes)
            .unwrap()
            .matched("cases/d.rs", false)
            .is_ignore();
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(metrics, ["a.rs", "cases/d.rs"]);
        assert_eq!(dupes, ["a.rs", "generated/c.rs"]);
        assert!(in_history);
    }

    #[test]
    fn sections_left_out_use_the_defaults() {
        let files = ["src/a.rs", "tests/b.rs"];
        for config in [None, Some("[ignore]\npaths = []\n")] {
            let dir = repo("defaults", config, &files);
            let metrics = walked(&dir, Check::Metrics);
            let dupes = walked(&dir, Check::Dupes);
            fs::remove_dir_all(&dir).unwrap();

            assert_eq!(metrics, ["src/a.rs", "tests/b.rs"], "{config:?}");
            assert_eq!(dupes, ["src/a.rs"], "{config:?}");
        }
    }

    #[test]
    fn a_section_replaces_its_defaults() {
        let dir = repo("replaced", Some("[dupes]\nignore = []\n"), &["tests/b.rs"]);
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
}
