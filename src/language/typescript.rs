use std::path::Path;

use super::{javascript, Language};

pub struct TypeScript;

impl Language for TypeScript {
    fn name(&self) -> &'static str {
        "TypeScript"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ts", "tsx", "mts", "cts"]
    }

    fn grammar(&self, path: &Path) -> Option<tree_sitter::Language> {
        // TSX is a separate grammar because `<T>` is ambiguous between a type
        // assertion and a JSX element.
        Some(if path.extension()? == "tsx" {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        } else {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
        })
    }

    fn identifiers(&self) -> &'static [&'static str] {
        &[
            "identifier",
            "property_identifier",
            "private_property_identifier",
            "shorthand_property_identifier",
            "shorthand_property_identifier_pattern",
            "statement_identifier",
            "type_identifier",
        ]
    }

    fn literals(&self) -> &'static [&'static str] {
        javascript::LITERALS
    }

    fn test_dirs(&self) -> &'static [&'static str] {
        javascript::TEST_DIRS
    }

    fn test_names(&self) -> &'static [&'static str] {
        javascript::TEST_NAMES
    }
}
