use std::path::Path;

use super::Language;

pub struct Elixir;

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

    fn test_dirs(&self) -> &'static [&'static str] {
        &["test"]
    }

    // ExUnit only runs files with this ending.
    fn test_names(&self) -> &'static [&'static str] {
        &["_test.exs"]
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
