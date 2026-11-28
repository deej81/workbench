use std::hash::{DefaultHasher, Hash, Hasher};

use tree_sitter::Node;

use crate::tools::dupes::values::Values;

pub(super) struct Shape {
    pub(super) hash: u64,
    /// Like `hash`, but with literal values included.
    pub(super) with_values: u64,
    pub(super) tokens: usize,
    pub(super) nodes: usize,
    pub(super) values: Values,
    /// A SQL literal.
    pub(super) sql: bool,
    /// Has a SQL literal as a direct child, like a call's arguments.
    pub(super) passes_sql: bool,
    /// What a match arm's pattern matches, for the match to compare.
    pub(super) pattern: Option<u64>,
    /// The method a match arm delegates to, for the match to compare.
    pub(super) delegates: Option<u64>,
    /// Only names and punctuation, or a list of them nested in itself, like
    /// the union `A | B | C`, which parses as `(A | B) | C`.
    pub(super) names_list: bool,
    /// Tokens that can't drift apart between copies: signatures and types the
    /// compiler checks, values-only bodies, and calls passing parameters
    /// straight through.
    pub(super) inert_tokens: usize,
}

impl Shape {
    /// The hash copies of this are grouped by.
    pub(super) fn copy_hash(&self) -> u64 {
        // Data with different values isn't a copy.
        if self.values.mostly() {
            self.with_values
        } else {
            self.hash
        }
    }

    pub(super) fn leaf(node: Node, text: &str, hashers: Hashers, literal: bool) -> Shape {
        Shape {
            hash: hashers.hasher.finish(),
            with_values: hashers.with_values.finish(),
            tokens: 1,
            nodes: 1,
            values: Values::leaf(node, text, literal),
            sql: false,
            passes_sql: false,
            pattern: None,
            delegates: None,
            names_list: !node.is_named(),
            inert_tokens: 0,
        }
    }
}

/// The hashers for `Shape`'s `hash` and `with_values`, which see the same
/// structure, so copies are found the same way whether values count or not.
pub(super) struct Hashers {
    pub(super) hasher: DefaultHasher,
    pub(super) with_values: DefaultHasher,
}

impl Hashers {
    pub(super) fn new() -> Self {
        Hashers {
            hasher: DefaultHasher::new(),
            with_values: DefaultHasher::new(),
        }
    }

    pub(super) fn hash(&mut self, value: impl Hash) {
        value.hash(&mut self.hasher);
        value.hash(&mut self.with_values);
    }
}
