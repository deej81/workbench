use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser};

use super::namesakes::Definition;
use super::sql::is_sql;
use super::{Group, Leaves, Location};
use crate::config;
use crate::language::{self, Language};
use crate::tools::reviewed::Review;
use shape::{Hashers, Shape};

mod interior;
mod runs;
mod shape;

// Tokens rather than lines, so formatting doesn't change what counts. 50 is
// jscpd's default and is roughly a 5–8 line function body. Lower thresholds
// mostly add short boilerplate, like one-line clauses and test setup.
const MIN_TOKENS: usize = 50;

// The clauses picking a query's rows are compared on their own, and are often
// a rule, like a join checking a record belongs to the user, so shorter copies
// count. A join and a `where:` on what it joined is about 25, while one on a
// field or two alone, below 20, is too common to be worth sharing.
const FILTER_MIN_TOKENS: usize = 20;

/// Copies by hash, the names and values in each file, and its private
/// functions.
type Fingerprints = (
    HashMap<u64, Group>,
    HashMap<PathBuf, Leaves>,
    Vec<Definition>,
);

pub(super) fn fingerprint(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> Fingerprints {
    let mut found: HashMap<u64, Group> = HashMap::new();
    let mut leaves = HashMap::new();
    let mut definitions = Vec::new();
    let mut parser = Parser::new();
    for (path, source) in files {
        let Some(lang) = language::for_path(&path) else {
            continue;
        };
        let Some(grammar) = lang.grammar(&path) else {
            continue;
        };
        parser
            .set_language(&grammar)
            .expect("grammar is compatible with the tree-sitter version");
        let Some(tree) = parser.parse(&source, None) else {
            continue;
        };
        let mut fingerprinter = Fingerprinter {
            lang,
            source: &source,
            path: &path,
            found: &mut found,
            definitions: &mut definitions,
            params: Vec::new(),
            contracts: 0,
            leaves: Vec::new(),
            leaf_starts: Vec::new(),
        };
        fingerprinter.visit(tree.root_node());
        let shown = fingerprinter.leaves;
        leaves.insert(path, Leaves { source, shown });
    }
    (found, leaves, definitions)
}

struct Fingerprinter<'a> {
    lang: &'a dyn Language,
    source: &'a [u8],
    path: &'a Path,
    found: &'a mut HashMap<u64, Group>,
    definitions: &'a mut Vec<Definition>,
    /// Parameters of the functions being visited, so calls passing them
    /// straight through can be recognised.
    params: Vec<&'a str>,
    /// How many trait or interface impls are around the node being visited.
    /// Their signatures must match the contract, so the compiler keeps copies
    /// of them in step.
    contracts: usize,
    /// The bytes of each name and value visited shown where copies differ,
    /// and where each starts.
    leaves: Vec<Range<usize>>,
    leaf_starts: Vec<usize>,
}

/// Copies mostly of signatures, types and pass-through calls have little that
/// could drift apart, so they aren't worth reporting.
fn worth_reporting(min_tokens: usize, tokens: usize, inert_tokens: usize) -> bool {
    tokens >= min_tokens && (tokens - inert_tokens) * 100 >= tokens * config::DUPES_DRIFT_PERCENT
}

impl<'a> Fingerprinter<'a> {
    fn visit(&mut self, node: Node) -> Shape {
        let kind = node.kind();
        let mut hashers = Hashers::new();
        hashers.hash(kind);
        let text = node.utf8_text(self.source).unwrap_or_default();
        if self.lang.identifiers().contains(&kind) {
            return self.visit_name(node, text, hashers);
        }
        if self.lang.literals().contains(&kind) {
            return self.visit_literal(node, text, hashers);
        }
        if node.child_count() == 0 {
            return Shape::leaf(node, text, hashers, false);
        }
        let shape = self.visit_interior(node, text, hashers);
        let reported = worth_reporting(MIN_TOKENS, shape.tokens, shape.inert_tokens);
        if reported {
            self.record(shape.copy_hash(), shape.nodes, node, node);
        }
        // Clauses are defined as a whole, once their run ends.
        if let Some(name) = self.lang.private_function(node, self.source) {
            if self.lang.clause(node, self.source).is_none() {
                self.define(name, shape.copy_hash(), reported, node, node);
            }
        }
        shape
    }

    fn visit_name(&mut self, node: Node, text: &str, mut hashers: Hashers) -> Shape {
        self.show(node);
        if self.lang.keywords().contains(&text) {
            hashers.hash(text);
        }
        let mut shape = Shape::leaf(node, text, hashers, false);
        shape.names_list = true;
        shape
    }

    fn visit_literal(&mut self, node: Node, text: &str, mut hashers: Hashers) -> Shape {
        self.show(node);
        text.split_whitespace()
            .for_each(|word| word.hash(&mut hashers.with_values));
        // A query is what a database call does, so two calls running
        // different queries aren't copies.
        let sql = is_sql(text);
        if sql {
            hashers.hasher = hashers.with_values.clone();
        }
        let mut shape = Shape::leaf(node, text, hashers, true);
        shape.sql = sql;
        shape
    }

    fn show(&mut self, leaf: Node) {
        self.leaves.push(leaf.byte_range());
        self.leaf_starts.push(leaf.start_byte());
    }

    /// Records a copy running from `first` to `last`.
    fn record(&mut self, hash: u64, nodes: usize, first: Node, last: Node) {
        let copy = self.location(first, last);
        self.found
            .entry(hash)
            .or_insert_with(|| Group {
                copies: Vec::new(),
                fingerprint: hash,
                differences: Vec::new(),
                partial_fixes: Vec::new(),
                review: Review::default(),
                nodes,
            })
            .copies
            .push(copy);
    }

    /// Records a private function running from `first` to `last`. `reported`
    /// is whether it's big enough to be found as a copy.
    fn define(&mut self, name: &str, hash: u64, reported: bool, first: Node, last: Node) {
        let copy = self.location(first, last);
        self.definitions.push(Definition {
            name: name.to_string(),
            copy,
            hash,
            reported,
        });
    }

    fn location(&self, first: Node, last: Node) -> Location {
        let end = last.end_position();
        // A node ending at column 0 ends with a newline, such as a whole
        // file, so its last line is the one before.
        let last_line = if end.column == 0 {
            end.row
        } else {
            end.row + 1
        };
        Location {
            path: self.path.to_path_buf(),
            lines: first.start_position().row + 1..=last_line,
            bytes: first.start_byte()..last.end_byte(),
            leaves: self
                .leaf_starts
                .partition_point(|&start| start < first.start_byte())
                ..self
                    .leaf_starts
                    .partition_point(|&start| start < last.end_byte()),
        }
    }

    /// The values and names `pattern` matches in `arm`, and the method the
    /// arm delegates to, if its body is only a call on what the pattern bound,
    /// like `x.path()`. Names the arm also uses elsewhere are bindings, like
    /// `item` in `fn item -> item.price`, which a renamed copy would rename,
    /// so they're left out of what the pattern matches.
    fn read_arm(&self, arm: Node, pattern: Node) -> (u64, Option<u64>) {
        let mut used = Vec::new();
        let mut used_values = 0;
        let mut cursor = arm.walk();
        for part in arm.children(&mut cursor).filter(|c| c.id() != pattern.id()) {
            self.leaves(part, &mut |is_name, text| {
                if is_name {
                    used.push(text);
                } else {
                    used_values += 1;
                }
            });
        }
        let mut matched = Vec::new();
        self.leaves(pattern, &mut |is_name, text| matched.push((is_name, text)));

        let mut hasher = DefaultHasher::new();
        for (is_name, text) in &matched {
            if !(*is_name && used.contains(text)) {
                text.hash(&mut hasher);
            }
        }
        let called: Vec<&str> = used
            .iter()
            .copied()
            .filter(|name| !matched.contains(&(true, name)))
            .collect();
        let delegates = (used_values == 0 && called.len() == 1 && used.len() > 1).then(|| {
            let mut method = DefaultHasher::new();
            called[0].hash(&mut method);
            method.finish()
        });
        (hasher.finish(), delegates)
    }

    fn arguments(node: Node) -> Option<Node> {
        let mut cursor = node.walk();
        node.child_by_field_name("arguments").or_else(|| {
            node.children(&mut cursor)
                .find(|child| child.kind() == "arguments")
        })
    }

    fn has_call(&self, node: Node) -> bool {
        let mut cursor = node.walk();
        Self::arguments(node).is_some()
            || node.children(&mut cursor).any(|child| self.has_call(child))
    }

    /// Whether `node` is a call whose arguments are all parameters of the
    /// functions around it.
    fn passes_params_through(&self, node: Node) -> bool {
        let Some(arguments) = Self::arguments(node) else {
            return false;
        };
        let mut cursor = arguments.walk();
        let mut passed = arguments
            .named_children(&mut cursor)
            .filter(|a| !a.is_extra())
            .peekable();
        passed.peek().is_some()
            && passed.all(|argument| {
                self.lang.identifiers().contains(&argument.kind())
                    && self
                        .params
                        .contains(&argument.utf8_text(self.source).unwrap_or_default())
            })
    }

    /// Calls `found` with each name and value under `node`, and whether it's a
    /// name.
    fn leaves(&self, node: Node, found: &mut impl FnMut(bool, &'a str)) {
        let kind = node.kind();
        let text = || node.utf8_text(self.source).unwrap_or_default();
        if self.lang.identifiers().contains(&kind) {
            found(true, text());
        } else if self.lang.literals().contains(&kind) {
            found(false, text());
        } else {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor).filter(|c| !c.is_extra()) {
                self.leaves(child, found);
            }
        }
    }
}
