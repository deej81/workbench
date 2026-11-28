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
mod tests;
