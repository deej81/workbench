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

    fn test_dirs(&self) -> &'static [&'static str] {
        &["tests", "benches"]
    }

    // Unit tests live beside the code, in items marked by an attribute among
    // the ones stacked before them.
    fn is_test_item(&self, node: tree_sitter::Node, source: &[u8]) -> bool {
        let mut before = node.prev_sibling();
        while let Some(sibling) = before.filter(|s| s.kind() == "attribute_item" || s.is_extra()) {
            let text = sibling.utf8_text(source).unwrap_or_default();
            if TEST_ATTRIBUTES.contains(&text) {
                return true;
            }
            before = sibling.prev_sibling();
        }
        false
    }
}

const TEST_ATTRIBUTES: &[&str] = &["#[test]", "#[cfg(test)]", "#[tokio::test]", "#[bench]"];
