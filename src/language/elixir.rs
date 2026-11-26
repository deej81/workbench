use std::path::Path;

use super::Language;

pub struct Elixir;

const DEFINITIONS: &[&str] = &["def", "defp", "defmacro", "defmacrop"];

impl Language for Elixir {
    fn name(&self) -> &'static str {
        "Elixir"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ex", "exs"]
    }

    fn grammar(&self, _path: &Path) -> Option<tree_sitter::Language> {
        Some(tree_sitter_elixir::LANGUAGE.into())
    }

    // Module names are included because renaming a module is as cosmetic as
    // renaming a variable.
    fn identifiers(&self) -> &'static [&'static str] {
        &["identifier", "alias"]
    }

    fn literals(&self) -> &'static [&'static str] {
        &[
            "atom",
            "quoted_atom",
            "keyword",
            "quoted_keyword",
            "string",
            "charlist",
            "sigil",
            "integer",
            "float",
            "char",
            "boolean",
            "nil",
        ]
    }

    // Clauses of `case`, `with`'s `else` and `fn` are all stab clauses.
    fn patterns(&self) -> &'static [(&'static str, &'static str)] {
        &[("stab_clause", "left")]
    }

    // A clause is a `def` with a body. One without, like `def put(conn, key)`,
    // only declares the defaults for the clauses after it.
    fn clause<'t>(
        &self,
        node: tree_sitter::Node<'t>,
        source: &'t [u8],
    ) -> Option<(&'t str, Option<tree_sitter::Node<'t>>)> {
        let definition = node.child_by_field_name("target")?.utf8_text(source).ok()?;
        if node.kind() != "call" || !DEFINITIONS.contains(&definition) {
            return None;
        }
        let mut cursor = node.walk();
        let arguments = node
            .children(&mut cursor)
            .find(|c| c.kind() == "arguments")?;
        let mut cursor = arguments.walk();
        let mut parts = arguments.named_children(&mut cursor);
        let head = parts.next()?;
        let inline_body = parts.any(|part| part.kind() == "keywords");
        let mut cursor = node.walk();
        let block_body = node.children(&mut cursor).any(|c| c.kind() == "do_block");
        if !inline_body && !block_body {
            return None;
        }
        // A guard follows the head, like `put(conn, key) when is_binary(key)`.
        let head = match head.kind() {
            "binary_operator" => head.child_by_field_name("left")?,
            _ => head,
        };
        let name = head.child_by_field_name("target").unwrap_or(head);
        let mut cursor = head.walk();
        let params = head.children(&mut cursor).find(|c| c.kind() == "arguments");
        Some((name.utf8_text(source).ok()?, params))
    }

    // Elixir has no reserved words for these, the grammar parses them as calls to
    // an identifier. Without this, `if x do … end` would match `foo x do … end`.
    fn keywords(&self) -> &'static [&'static str] {
        &[
            "def",
            "defp",
            "defmacro",
            "defmacrop",
            "defmodule",
            "defstruct",
            "defimpl",
            "defprotocol",
            "if",
            "unless",
            "case",
            "cond",
            "with",
            "for",
            "receive",
            "try",
            "quote",
            "unquote",
            "import",
            "alias",
            "require",
            "use",
        ]
    }
}
