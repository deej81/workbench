use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use ignore::overrides::{Override, OverrideBuilder};
use ignore::WalkBuilder;
use tree_sitter::Node;

use crate::config;
use crate::dupes;
use crate::language::{self, Language};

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

/// The measures, and each tool, which can skip paths of their own.
#[derive(Clone, Copy)]
pub enum Check {
    Measures,
    Dupes,
    Layout,
}

impl Check {
    /// The config sections whose `ignore` lists it skips, besides `[ignore]`.
    fn sections(self) -> &'static [&'static str] {
        match self {
            Check::Measures => &["measures"],
            Check::Dupes => &["tools", "tools.dupes"],
            Check::Layout => &["tools", "tools.layout"],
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
    for pattern in config::ignored(root, check.sections())? {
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
    /// In its own lines, leaving out functions that are mostly values. 0
    /// where the file has no functions and `None` where its language has no
    /// parser.
    pub longest_function: Option<usize>,
    /// The deepest nesting of any function, `None` where the language has no
    /// parser.
    pub nesting: Option<usize>,
}

pub fn measure(path: &Path, bytes: &[u8]) -> Option<Measures> {
    measure_with(bytes, functions(path, bytes).as_deref())
}

/// Like `measure`, from the file's functions where they're already found.
pub fn measure_with(bytes: &[u8], functions: Option<&[Function]>) -> Option<Measures> {
    Some(Measures {
        lines: line_count(bytes)?,
        complexity: complexity(bytes),
        longest_function: functions.map(|functions| {
            functions
                .iter()
                .filter(|function| !function.mostly_values)
                .map(|function| function.own_lines)
                .max()
                .unwrap_or(0)
        }),
        nesting: functions.map(|functions| {
            functions
                .iter()
                .map(|function| function.nesting)
                .max()
                .unwrap_or(0)
        }),
    })
}

pub fn file_measures(root: &Path) -> io::Result<Vec<(PathBuf, Measures)>> {
    Ok(walk(root, Check::Measures)?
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

/// A function a file defines.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: Option<String>,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    /// Lines outside the functions nested in it, so a function wrapping
    /// others, like a test suite's `describe`, isn't measured as all of them.
    pub own_lines: usize,
    /// Levels of control flow, 0 for a straight-line body.
    pub nesting: usize,
    /// Its own lines are mostly literal values, like a table of translations,
    /// by the rule duplicate detection uses.
    pub mostly_values: bool,
}

/// The functions in a file, in the order they start, or `None` where its
/// language has no parser.
pub fn functions(path: &Path, bytes: &[u8]) -> Option<Vec<Function>> {
    let (lang, tree) = language::parse(path, bytes)?;
    let mut functions = Vec::new();
    let mut cursor = tree.walk();
    // Iterative, because recursing would overflow the stack on deeply nested code.
    loop {
        let node = cursor.node();
        if lang.is_function(node, bytes) {
            functions.push(function(lang, node, bytes));
        }
        if cursor.goto_first_child() || cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() {
                return Some(functions);
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

fn function(lang: &dyn Language, node: Node, source: &[u8]) -> Function {
    let is_nested = |n: Node| n.id() != node.id() && lang.is_function(n, source);
    let mut nested_rows: Vec<RangeInclusive<usize>> = Vec::new();
    let mut nesting = 0;
    let mut stack = vec![(node, 0)];
    while let Some((n, depth)) = stack.pop() {
        let opens = n.id() != node.id() && lang.opens_nesting(n, source);
        let depth = depth + usize::from(opens);
        nesting = nesting.max(depth);
        if is_nested(n) {
            nested_rows.push(rows_of_nested(n, source));
            // A closure passed inline is part of the logic around it, so
            // it nests. Any other function is measured on its own.
            if !opens {
                continue;
            }
        }
        let mut cursor = n.walk();
        stack.extend(n.children(&mut cursor).map(|child| (child, depth)));
    }
    let rows = node.start_position().row..=node.end_position().row;
    Function {
        name: lang.function_name(node, source).map(str::to_string),
        lines: rows.start() + 1..=rows.end() + 1,
        own_lines: rows.count() - row_count(nested_rows),
        nesting,
        mostly_values: dupes::values(lang, node, source, &is_nested).mostly(),
    }
}

// A nested function starting after other code, like the callback in
// `items.map(|item| {`, leaves that line to the function around it.
fn rows_of_nested(node: Node, source: &[u8]) -> RangeInclusive<usize> {
    let start = node.start_position();
    let line_start = node.start_byte() - start.column;
    let shares_line = !source[line_start..node.start_byte()]
        .iter()
        .all(u8::is_ascii_whitespace);
    start.row + usize::from(shares_line)..=node.end_position().row
}

/// Rows covered by any of `ranges`, counting overlaps once.
fn row_count(mut ranges: Vec<RangeInclusive<usize>>) -> usize {
    ranges.sort_by_key(|range| *range.start());
    let mut count = 0;
    let mut next = 0;
    for range in ranges {
        let start = (*range.start()).max(next);
        if start <= *range.end() {
            count += range.end() - start + 1;
            next = range.end() + 1;
        }
    }
    count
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

    fn function(path: &str, source: &str, name: &str) -> Function {
        functions(Path::new(path), source.as_bytes())
            .unwrap()
            .into_iter()
            .find(|function| function.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no function {name}"))
    }

    #[test]
    fn longest_function_spans_its_lines() {
        let rust = "fn a() {}\n\nfn b() {\n    c();\n}\n";
        let elixir =
            "defmodule A do\n  def a(x) when x > 0 do\n    x\n  end\n\n  def a(_), do: 0\nend\n";
        let longest = |path, source: &str| {
            measure(Path::new(path), source.as_bytes()).and_then(|m| m.longest_function)
        };
        assert_eq!(longest("a.rs", rust), Some(3));
        assert_eq!(longest("a.ex", elixir), Some(3));
        assert_eq!(longest("a.md", "# fn a() {}\n"), None);
        assert_eq!(function("a.rs", rust, "b").lines, 3..=5);
    }

    #[test]
    fn own_lines_leave_out_nested_functions() {
        let wrapper = r#"describe("a", () => {
  const setup = () => {
    return 1;
  };
  test("b", () => {
    expect(setup()).toBe(1);
    expect(setup()).toBe(1);
  });
});
"#;
        let rust = "fn outer() {\n    fn inner() {\n        a();\n    }\n    inner();\n}\n";
        let elixir = "def a(xs) do\n  Enum.map(xs, fn x ->\n    x + 1\n  end)\nend\n";
        let functions = functions(Path::new("a.test.ts"), wrapper.as_bytes()).unwrap();
        // The callback passed to `describe` has no name.
        assert_eq!(functions[0].own_lines, 4);
        assert_eq!(function("a.test.ts", wrapper, "setup").own_lines, 3);
        assert_eq!(function("a.rs", rust, "outer").own_lines, 3);
        // `Enum.map(xs, fn x ->` stays a line of `a`.
        assert_eq!(function("a.ex", elixir, "a").own_lines, 3);
    }

    #[test]
    fn functions_mostly_of_values_are_left_out_of_the_longest() {
        let locale = r#"const error = () => {
  const Sizable = {
    string: { unit: "characters", verb: "to have" },
    file: { unit: "bytes", verb: "to have" },
    array: { unit: "items", verb: "to have" },
  };
  return (issue) => Sizable[issue.origin];
};

function check(a) {
  validate(a);
}
"#;
        let error = function("en.ts", locale, "error");
        assert!(error.mostly_values);
        assert!(!function("en.ts", locale, "check").mostly_values);
        let measures = measure(Path::new("en.ts"), locale.as_bytes()).unwrap();
        assert_eq!(measures.longest_function, Some(3));
    }

    #[test]
    fn nesting_counts_control_flow_only() {
        let rust = r#"fn a(x: u8) -> u8 {
    if x == 0 {
        0
    } else if x == 1 {
        match x {
            _ => 1,
        }
    } else {
        2
    }
}

fn b() -> Vec<u8> {
    let p = Point {
        x: call(
            other(1),
        ),
    };
    items.iter().map(|i| {
        if i { 1 } else { 0 }
    }).collect()
}
"#;
        let tsx = r#"function BlogToc({ items }) {
  return (
    <nav>
      <ul>
        <li>
          {items.map((item) => (
            <a href={item.url}>{item.title}</a>
          ))}
        </li>
      </ul>
    </nav>
  );
}
"#;
        let elixir = r#"def a(conn) do
  doc = """
    indented
      text
  """
  opts = %{
    a: %{b: 1}
  }
  case conn do
    nil ->
      Enum.each(opts, fn x ->
        if x, do: x
      end)
  end
end
"#;
        let straight = "fn a() {\n    b();\n}\n";
        assert_eq!(function("a.rs", rust, "a").nesting, 2);
        assert_eq!(function("a.rs", rust, "b").nesting, 2);
        assert_eq!(function("a.tsx", tsx, "BlogToc").nesting, 1);
        assert_eq!(function("a.ex", elixir, "a").nesting, 3);
        assert_eq!(function("a.rs", straight, "a").nesting, 0);
        let measures = measure(Path::new("a.rs"), rust.as_bytes()).unwrap();
        assert_eq!(measures.nesting, Some(2));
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
}
