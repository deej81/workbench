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

    fn test_dirs(&self) -> &'static [&'static str] {
        TEST_DIRS
    }

    fn test_names(&self) -> &'static [&'static str] {
        TEST_NAMES
    }
}

pub const TEST_DIRS: &[&str] = &["test", "tests", "__tests__"];
pub const TEST_NAMES: &[&str] = &[".test.", ".spec."];
