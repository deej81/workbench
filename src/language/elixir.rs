use std::path::Path;

use super::Language;

pub struct Elixir;

const DEFINITIONS: &[&str] = &["def", "defp", "defmacro", "defmacrop"];

const NESTING: &[&str] = &[
    "if", "unless", "case", "cond", "with", "for", "receive", "try",
];

const FILTERS: &[&str] = &[
    "join",
    "inner_join",
    "left_join",
    "right_join",
    "full_join",
    "cross_join",
    "inner_lateral_join",
    "left_lateral_join",
    "on",
    "where",
    "or_where",
];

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

    // Each clause is measured on its own, since a reader takes them one at a time.
    fn is_function(&self, node: tree_sitter::Node, source: &[u8]) -> bool {
        node.kind() == "anonymous_function" || self.clause(node, source).is_some()
    }

    fn function_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        Some(self.clause(node, source)?.0)
    }

    fn private_function<'t>(
        &self,
        node: tree_sitter::Node<'t>,
        source: &'t [u8],
    ) -> Option<&'t str> {
        let definition = node.child_by_field_name("target")?.utf8_text(source).ok()?;
        if !matches!(definition, "defp" | "defmacrop") {
            return None;
        }
        Some(self.clause(node, source)?.0)
    }

    fn opens_nesting(&self, node: tree_sitter::Node, source: &[u8]) -> bool {
        match node.kind() {
            "call" => node
                .child_by_field_name("target")
                .and_then(|target| target.utf8_text(source).ok())
                .is_some_and(|target| NESTING.contains(&target)),
            "anonymous_function" => node.parent().is_some_and(|p| p.kind() == "arguments"),
            _ => false,
        }
    }

    // Only inside `from`, so options like `where:` passed elsewhere aren't taken
    // for a query's.
    fn filters_rows(&self, node: tree_sitter::Node, source: &[u8]) -> bool {
        let in_from = node
            .parent()
            .and_then(|keywords| keywords.parent())
            .and_then(|arguments| arguments.parent())
            .and_then(|call| call.child_by_field_name("target"))
            .is_some_and(|target| target.utf8_text(source) == Ok("from"));
        let key = node
            .child_by_field_name("key")
            .and_then(|key| key.utf8_text(source).ok())
            .unwrap_or_default()
            .trim_end()
            .trim_end_matches(':');
        node.kind() == "pair" && in_from && FILTERS.contains(&key)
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
