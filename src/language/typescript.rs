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

    fn is_function(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        javascript::FUNCTIONS.contains(&node.kind())
    }

    fn function_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        javascript::function_name(node, source)
    }

    fn private_function<'t>(
        &self,
        node: tree_sitter::Node<'t>,
        source: &'t [u8],
    ) -> Option<&'t str> {
        javascript::private_function(node, source)
    }

    fn opens_nesting(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        javascript::opens_nesting(node)
    }
}
