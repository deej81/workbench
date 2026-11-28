use tree_sitter::Node;

use crate::config;
use crate::language::Language;

/// How much of a block of code's text is literal values.
#[derive(Clone, Copy)]
pub struct Values {
    bytes: usize,
    literal_bytes: usize,
    /// Every named leaf is a literal. Punctuation and keywords are unnamed.
    only: bool,
}

impl Values {
    pub(super) fn leaf(node: Node, text: &str, literal: bool) -> Self {
        Values {
            bytes: text.len(),
            literal_bytes: if literal { text.len() } else { 0 },
            only: literal || !node.is_named(),
        }
    }

    pub(super) fn none() -> Self {
        Values {
            bytes: 0,
            literal_bytes: 0,
            only: true,
        }
    }

    pub(super) fn add(&mut self, child: Values) {
        self.bytes += child.bytes;
        self.literal_bytes += child.literal_bytes;
        self.only &= child.only;
    }

    /// Only values, and at least one.
    pub(super) fn is_data(self) -> bool {
        self.only && self.literal_bytes > 0
    }

    // A key holding a value is a row of data, like `unit: "Zeichen"`, so
    // the key counts as data too. A key holding code stays structure.
    pub(super) fn add_key_holding(&mut self, key: Values) {
        self.literal_bytes += key.bytes;
        self.only = true;
    }

    /// Mostly values means data, like a table of struct entries or
    /// translations, rather than logic.
    pub fn mostly(self) -> bool {
        self.literal_bytes * 100 >= self.bytes * config::DUPES_LITERAL_PERCENT
    }
}

/// The children of `node` holding a key and its value, if it's a pair.
pub(super) fn key_and_value(node: Node) -> (Option<Node>, Option<Node>) {
    let value = node.child_by_field_name("value");
    (value.and_then(|_| node.child_by_field_name("key")), value)
}

/// The values in `node`, counted as duplicate detection counts them, leaving
/// out the children `skip` picks.
pub fn values(
    lang: &dyn Language,
    node: Node,
    source: &[u8],
    skip: &impl Fn(Node) -> bool,
) -> Values {
    let kind = node.kind();
    let text = node.utf8_text(source).unwrap_or_default();
    if lang.identifiers().contains(&kind) {
        return Values::leaf(node, text, false);
    }
    if lang.literals().contains(&kind) || node.child_count() == 0 {
        return Values::leaf(node, text, lang.literals().contains(&kind));
    }
    let (key, value) = key_and_value(node);
    let mut total = Values::none();
    let mut key_values = None;
    let mut value_is_data = false;
    let mut cursor = node.walk();
    for child in node
        .children(&mut cursor)
        .filter(|c| !c.is_extra() && !lang.is_test_item(*c, source) && !skip(*c))
    {
        let child_values = values(lang, child, source, skip);
        total.add(child_values);
        if key.is_some_and(|key| key.id() == child.id()) {
            key_values = Some(child_values);
        }
        if value.is_some_and(|value| value.id() == child.id()) {
            value_is_data = child_values.is_data();
        }
    }
    if let Some(key_values) = key_values.filter(|_| value_is_data) {
        total.add_key_holding(key_values);
    }
    total
}
