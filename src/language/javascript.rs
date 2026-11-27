use std::path::Path;

use super::Language;

pub struct JavaScript;

// Template strings count as one value even when code is substituted in. The
// substitutions are rarely big enough to hide a duplicate.
pub const LITERALS: &[&str] = &[
    "string",
    "template_string",
    "number",
    "regex",
    "true",
    "false",
    "null",
    "undefined",
    "jsx_text",
];

pub const FUNCTIONS: &[&str] = &[
    "function_declaration",
    "function_expression",
    "generator_function_declaration",
    "generator_function",
    "arrow_function",
    "method_definition",
];

impl Language for JavaScript {
    fn name(&self) -> &'static str {
        "JavaScript"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["js", "jsx", "mjs", "cjs"]
    }

    fn grammar(&self, _path: &Path) -> Option<tree_sitter::Language> {
        Some(tree_sitter_javascript::LANGUAGE.into())
    }

    fn identifiers(&self) -> &'static [&'static str] {
        &[
            "identifier",
            "property_identifier",
            "private_property_identifier",
            "shorthand_property_identifier",
            "shorthand_property_identifier_pattern",
            "statement_identifier",
        ]
    }

    fn literals(&self) -> &'static [&'static str] {
        LITERALS
    }

    fn is_function(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        FUNCTIONS.contains(&node.kind())
    }
}
