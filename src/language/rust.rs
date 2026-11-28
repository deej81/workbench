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

    fn is_function(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        matches!(node.kind(), "function_item" | "closure_expression")
    }

    // An impl is known by its type, as one type's methods are all in its impls.
    fn item_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        let field = if node.kind() == "impl_item" {
            "type"
        } else {
            "name"
        };
        node.child_by_field_name(field)?.utf8_text(source).ok()
    }

    // Free functions only: those in an impl or trait are methods, and those
    // nested in a function belong to it. Each binary has its own `main`.
    fn private_function<'t>(
        &self,
        node: tree_sitter::Node<'t>,
        source: &'t [u8],
    ) -> Option<&'t str> {
        if node.kind() != "function_item" {
            return None;
        }
        let mut cursor = node.walk();
        if node
            .children(&mut cursor)
            .any(|c| c.kind() == "visibility_modifier")
        {
            return None;
        }
        let parent = node.parent()?;
        let in_module = match parent.kind() {
            "source_file" => true,
            "declaration_list" => parent.parent()?.kind() == "mod_item",
            _ => false,
        };
        if !in_module {
            return None;
        }
        self.function_name(node, source)
            .filter(|&name| name != "main")
    }

    // An `else if` continues its chain rather than nesting in it.
    fn opens_nesting(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        // Finding a parent walks down from the root, so only kinds that need it do.
        let parent = || node.parent().map(|parent| parent.kind());
        match node.kind() {
            "if_expression" => parent() != Some("else_clause"),
            "match_expression" | "for_expression" | "while_expression" | "loop_expression" => true,
            "closure_expression" => parent() == Some("arguments"),
            _ => false,
        }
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

    fn builds_from(&self, node: tree_sitter::Node, source: &[u8], params: &[&str]) -> bool {
        if node.kind() != "struct_expression" {
            return false;
        }
        let Some(fields) = node.child_by_field_name("body") else {
            return false;
        };
        let mut cursor = fields.walk();
        let mut fields = fields.named_children(&mut cursor).filter(|f| !f.is_extra());
        fields.all(|field| {
            field
                .child_by_field_name("value")
                .or_else(|| field.named_child(0))
                .is_some_and(|value| reads(value, source, params))
        })
    }
}

// A parameter, a field of one, a copy of either, or a path like
// `Event::Opened`.
fn reads(node: tree_sitter::Node, source: &[u8], params: &[&str]) -> bool {
    match node.kind() {
        "identifier" => params.contains(&node.utf8_text(source).unwrap_or_default()),
        "scoped_identifier" => true,
        "field_expression" => node
            .child_by_field_name("value")
            .is_some_and(|value| reads(value, source, params)),
        "call_expression" => {
            let copied = node
                .child_by_field_name("function")
                .filter(|function| function.kind() == "field_expression")
                .filter(|function| {
                    function.child_by_field_name("field").is_some_and(|method| {
                        COPIES.contains(&method.utf8_text(source).unwrap_or_default())
                    })
                })
                .and_then(|function| function.child_by_field_name("value"));
            let no_arguments = node
                .child_by_field_name("arguments")
                .is_some_and(|arguments| arguments.named_child_count() == 0);
            no_arguments && copied.is_some_and(|value| reads(value, source, params))
        }
        _ => false,
    }
}

const COPIES: &[&str] = &["clone", "to_owned"];

const TEST_ATTRIBUTES: &[&str] = &["#[test]", "#[cfg(test)]", "#[tokio::test]", "#[bench]"];
