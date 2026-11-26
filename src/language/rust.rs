use std::path::Path;

use super::Language;

pub struct Rust;

impl Language for Rust {
    fn name(&self) -> &'static str {
        "Rust"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["rs"]
    }

    fn grammar(&self, _path: &Path) -> Option<tree_sitter::Language> {
        Some(tree_sitter_rust::LANGUAGE.into())
    }

    fn identifiers(&self) -> &'static [&'static str] {
        &[
            "identifier",
            "field_identifier",
            "type_identifier",
            "shorthand_field_identifier",
        ]
    }

    fn literals(&self) -> &'static [&'static str] {
        &[
            "string_literal",
            "raw_string_literal",
            "char_literal",
            "integer_literal",
            "float_literal",
            "boolean_literal",
        ]
    }

    fn patterns(&self) -> &'static [(&'static str, &'static str)] {
        &[("match_arm", "pattern")]
    }
}
