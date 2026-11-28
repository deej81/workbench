//! The text embeddings are made from: whole files, and the functions in them.
//! Comments are taken out so that similar prose doesn't pass for similar code.

use std::fs;
use std::io;
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tree_sitter::{Node, Tree};

use crate::files::{self, Check};
use crate::language;

pub struct Function {
    pub path: PathBuf,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    pub text: String,
    /// Of `text`, so an embedding already paid for is reused until the code
    /// changes, wherever the function has moved to.
    pub hash: String,
}

/// Each file's text without comments, for files whose language has a grammar.
pub fn files(root: &Path, check: Check) -> io::Result<Vec<(PathBuf, String)>> {
    Ok(files::walk(root, check)?
        .filter_map(|path| {
            let text = without_comments(&path, &fs::read(root.join(&path)).ok()?)?;
            Some((path, text))
        })
        .collect())
}

pub fn functions(root: &Path, check: Check) -> io::Result<Vec<Function>> {
    Ok(files::walk(root, check)?
        .filter_map(|path| {
            let bytes = fs::read(root.join(&path)).ok()?;
            Some(functions_in(&path, &bytes))
        })
        .flatten()
        .collect())
}

/// `None` where the language has no grammar to find comments with.
pub fn without_comments(path: &Path, bytes: &[u8]) -> Option<String> {
    let (_, tree) = language::parse(path, bytes)?;
    Some(strip(bytes, tree.root_node(), &comments(&tree)))
}

/// Functions inside another, like closures, are left in the one around them
/// rather than taken out on their own.
pub fn functions_in(path: &Path, bytes: &[u8]) -> Vec<Function> {
    let Some((lang, tree)) = language::parse(path, bytes) else {
        return Vec::new();
    };
    let comments = comments(&tree);
    let mut found = Vec::new();
    let mut cursor = tree.walk();
    // Iterative, because recursing would overflow the stack on deeply nested code.
    loop {
        let node = cursor.node();
        let is_function = lang.is_function(node, bytes);
        if is_function {
            let text = strip(bytes, node, &comments);
            found.push(Function {
                path: path.to_path_buf(),
                lines: node.start_position().row + 1..=node.end_position().row + 1,
                hash: hash(&text),
                text,
            });
        }
        if (!is_function && cursor.goto_first_child()) || cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() {
                return found;
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

/// A hex SHA-256, since embeddings are cached across runs and std's hashers
/// can change between Rust releases.
pub fn hash(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// The grammars' only extras besides whitespace are comments.
pub fn comments(tree: &Tree) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.is_extra() {
            found.push(node.byte_range());
        }
        if (!node.is_extra() && cursor.goto_first_child()) || cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() {
                return found;
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

/// `node`'s text without the comments in it, dedented so a method reads the
/// same as a function at the top level.
fn strip(source: &[u8], node: Node, comments: &[Range<usize>]) -> String {
    let span = node.byte_range();
    let mut kept = Vec::new();
    let mut at = span.start;
    for comment in comments
        .iter()
        .filter(|c| c.start >= span.start && c.end <= span.end)
    {
        let removed = removal(source, comment);
        kept.extend_from_slice(&source[at..removed.start.max(at)]);
        at = at.max(removed.end.min(span.end));
    }
    kept.extend_from_slice(&source[at..span.end]);
    // The first line's indentation rather than the node's column, since a
    // callback like `it("a", () => {` starts partway along its line.
    let first_line = &source[span.start - node.start_position().column..span.start];
    let dedent = first_line
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    String::from_utf8_lossy(&kept)
        .split('\n')
        .enumerate()
        .map(|(i, line)| match i {
            0 => line,
            _ => {
                let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
                &line[indent.min(dedent)..]
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What to cut for `comment`: its whole line when it's alone on one, so no
/// blank line is left behind, or else it and the space separating it from
/// the code beside it.
fn removal(source: &[u8], comment: &Range<usize>) -> Range<usize> {
    // Some grammars end a line comment with its newline.
    let end = if source[comment.end - 1] == b'\n' {
        comment.end - 1
    } else {
        comment.end
    };
    let line_start = source[..comment.start]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let line_end = source[end..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(source.len(), |i| end + i);
    let blank = |bytes: &[u8]| bytes.iter().all(u8::is_ascii_whitespace);
    let code_after = !blank(&source[end..line_end]);
    if blank(&source[line_start..comment.start]) && !code_after {
        line_start..(line_end + 1).min(source.len())
    } else if code_after {
        let after = source[end..line_end]
            .iter()
            .position(|&b| b != b' ' && b != b'\t')
            .map_or(line_end, |i| end + i);
        comment.start..after
    } else {
        let before = source[line_start..comment.start]
            .iter()
            .rposition(|&b| b != b' ' && b != b'\t')
            .map_or(line_start, |i| line_start + i + 1);
        before..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(path: &str, source: &str) -> Vec<String> {
        functions_in(Path::new(path), source.as_bytes())
            .into_iter()
            .map(|function| function.text)
            .collect()
    }

    #[test]
    fn files_lose_their_comments() {
        let rust = "//! Module.\nuse a; // why\n\n/* block */ fn b() {}\n";
        assert_eq!(
            without_comments(Path::new("a.rs"), rust.as_bytes()).as_deref(),
            Some("use a;\n\nfn b() {}\n")
        );
        assert_eq!(without_comments(Path::new("a.md"), b"# a\n"), None);
    }

    #[test]
    fn functions_lose_their_comments_and_indentation() {
        let rust = "\
/// Docs.
impl A {
    fn a(&self) {
        // Alone on its line.
        b(); // After code.
        c(/* inline */ 1);
    }
}
";
        assert_eq!(
            texts("a.rs", rust),
            ["fn a(&self) {\n    b();\n    c(1);\n}"]
        );
    }

    #[test]
    fn functions_keep_the_ones_inside_them() {
        let ts = "function a() {\n  return [1].map((x) => x);\n}\n";
        assert_eq!(texts("a.ts", ts), [ts.trim_end()]);
        let callback = "describe(\"a\", () => {\n  it(\"b\", () => {\n    c();\n  });\n});\n";
        assert_eq!(
            texts("a.test.ts", callback),
            ["() => {\n  it(\"b\", () => {\n    c();\n  });\n}"]
        );
    }

    #[test]
    fn hashes_ignore_comments_and_location() {
        let a = functions_in(Path::new("a.rs"), b"fn a() {\n    b();\n}\n");
        let moved = functions_in(
            Path::new("b.rs"),
            b"impl A {\n    fn a() {\n        // Why.\n        b();\n    }\n}\n",
        );
        let changed = functions_in(Path::new("a.rs"), b"fn a() {\n    c();\n}\n");
        assert_eq!(a[0].hash, moved[0].hash);
        assert_ne!(a[0].hash, changed[0].hash);
        assert_eq!(
            hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn each_elixir_clause_is_a_function() {
        let elixir = "\
defmodule A do
  # Comment.
  def a(0), do: 0

  def a(x) do
    # Comment.
    x
  end
end
";
        let functions = functions_in(Path::new("a.ex"), elixir.as_bytes());
        let found: Vec<_> = functions
            .iter()
            .map(|f| (f.lines.clone(), f.text.as_str()))
            .collect();
        assert_eq!(
            found,
            [(3..=3, "def a(0), do: 0"), (5..=8, "def a(x) do\n  x\nend")]
        );
    }
}
