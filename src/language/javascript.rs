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

// A function without a name of its own takes the one it's assigned to, like
// `const parse = () => …` or `{ parse: () => … }`.
pub fn function_name<'t>(node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
    let parent = node.parent();
    let name = node
        .child_by_field_name("name")
        .or_else(|| parent?.child_by_field_name("name"))
        .or_else(|| parent?.child_by_field_name("key"))?;
    name.utf8_text(source).ok()
}

// One declared at the top of a module and not exported, like `function parse`
// or `const parse = () => …`.
pub fn private_function<'t>(node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
    let declaration = match node.kind() {
        "function_declaration" | "generator_function_declaration" => node,
        "arrow_function" | "function_expression" => node
            .parent()
            .filter(|p| p.kind() == "variable_declarator")?
            .parent()?,
        _ => return None,
    };
    if declaration.parent()?.kind() != "program" {
        return None;
    }
    function_name(node, source)
}

// An `else if` continues its chain rather than nesting in it.
pub fn opens_nesting(node: tree_sitter::Node) -> bool {
    // Finding a parent walks down from the root, so only kinds that need it do.
    let parent = || node.parent().map(|parent| parent.kind());
    match node.kind() {
        "if_statement" => parent() != Some("else_clause"),
        "switch_statement" | "for_statement" | "for_in_statement" | "while_statement"
        | "do_statement" | "try_statement" => true,
        kind => FUNCTIONS.contains(&kind) && parent() == Some("arguments"),
    }
}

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

    fn function_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        function_name(node, source)
    }

    fn private_function<'t>(
        &self,
        node: tree_sitter::Node<'t>,
        source: &'t [u8],
    ) -> Option<&'t str> {
        private_function(node, source)
    }

    fn opens_nesting(&self, node: tree_sitter::Node, _source: &[u8]) -> bool {
        opens_nesting(node)
    }
}
