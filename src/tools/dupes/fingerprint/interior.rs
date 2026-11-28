use std::hash::{Hash, Hasher};
use std::mem;

use tree_sitter::Node;

use super::runs::Clauses;
use super::shape::{Hashers, Shape};
use super::{Fingerprinter, MIN_TOKENS};
use crate::language::Language;
use crate::tools::dupes::values::{key_and_value, Values};

/// An interior node being visited, and what its children add up to so far.
struct Interior<'t> {
    node: Node<'t>,
    hashers: Hashers,
    body: Option<Node<'t>>,
    pattern: Option<Node<'t>>,
    key: Option<Node<'t>>,
    value: Option<Node<'t>>,
    checked: [Option<Node<'t>>; 4],
    callee: Option<Node<'t>>,
    tokens: usize,
    nodes: usize,
    values: Values,
    inert_tokens: usize,
    passes_sql: bool,
    calls_sql: bool,
    names_list: bool,
    names: Vec<&'t str>,
    pattern_matches: Option<u64>,
    delegates: Option<u64>,
    arms_delegate_to: Vec<u64>,
    clauses: Option<Clauses<'t>>,
    filters: Vec<Vec<(Node<'t>, Shape)>>,
    key_values: Option<Values>,
    value_is_data: bool,
    callee_drift: usize,
}

impl<'t> Interior<'t> {
    fn new(node: Node<'t>, hashers: Hashers, lang: &dyn Language, in_contract: bool) -> Self {
        let (key, value) = key_and_value(node);
        Interior {
            node,
            hashers,
            body: function_body(node),
            pattern: arm_pattern(node, lang),
            key,
            value,
            // A trait or interface fixes the signatures implementing it, so the
            // compiler keeps copies of them in step. Elsewhere they can drift.
            checked: ["parameters", "return_type", "type_parameters", "type"]
                .map(|field| node.child_by_field_name(field).filter(|_| in_contract)),
            callee: node
                .child_by_field_name("function")
                .or_else(|| node.child_by_field_name("target")),
            tokens: 0,
            nodes: 1,
            values: Values::none(),
            inert_tokens: 0,
            passes_sql: false,
            calls_sql: false,
            names_list: true,
            names: Vec::new(),
            pattern_matches: None,
            delegates: None,
            arms_delegate_to: Vec::new(),
            clauses: None,
            filters: vec![Vec::new()],
            key_values: None,
            value_is_data: false,
            callee_drift: 0,
        }
    }

    fn add_totals(&mut self, child: Node, shape: &Shape) {
        shape.hash.hash(&mut self.hashers.hasher);
        shape.with_values.hash(&mut self.hashers.with_values);
        self.tokens += shape.tokens;
        self.nodes += shape.nodes;
        self.values.add(shape.values);
        self.passes_sql |= shape.sql;
        self.calls_sql |= shape.passes_sql;
        self.names_list &=
            shape.names_list && (shape.nodes == 1 || child.kind() == self.node.kind());
    }

    // A key holding data still names a setting, like `validate_unique:
    // false`, and code setting other options does something else, so it's
    // compared even where values aren't.
    fn hash_key_holding_data(&mut self, source: &[u8]) {
        if let Some(key) = self.key.filter(|_| self.value_is_data) {
            if let Some(key_values) = self.key_values {
                self.values.add_key_holding(key_values);
            }
            let name = key.utf8_text(source).unwrap_or_default();
            self.hashers.hash(name);
        }
    }

    // A query builder like `select_orders!("WHERE o.id = ?")` picks the
    // table by its name, so the same clause on another table is another
    // query.
    fn hash_sql_builder_names(&mut self) {
        if self.calls_sql {
            self.hashers.hash(&self.names);
        }
    }

    // A match whose arms each pass the call to the variant inside, like
    // `Disk(x) => x.path()`, is what it delegates to. One arm doing so,
    // like `fn item -> item.price`, is just a renamable function.
    fn hash_arm_delegation(&mut self) {
        self.arms_delegate_to.sort_unstable();
        for pair in self
            .arms_delegate_to
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
        {
            self.hashers.hash(pair[0]);
        }
    }

    fn into_shape(self) -> Shape {
        Shape {
            hash: self.hashers.hasher.finish(),
            with_values: self.hashers.with_values.finish(),
            tokens: self.tokens,
            nodes: self.nodes,
            values: self.values,
            sql: false,
            passes_sql: self.passes_sql,
            pattern: self.pattern_matches,
            delegates: self.delegates,
            names_list: self.names_list,
            inert_tokens: self.inert_tokens,
        }
    }
}

// Grammars name a function's parts with these fields. Loops and classes have a
// body but no parameters.
fn function_body(node: Node) -> Option<Node> {
    node.child_by_field_name("parameters")
        .and_then(|_| node.child_by_field_name("body"))
}

fn arm_pattern<'t>(node: Node<'t>, lang: &dyn Language) -> Option<Node<'t>> {
    let kind = node.kind();
    lang.patterns()
        .iter()
        .find(|(pattern_kind, _)| *pattern_kind == kind)
        .and_then(|(_, field)| node.child_by_field_name(field))
}

fn is_node(candidate: Option<Node>, node: Node) -> bool {
    candidate.is_some_and(|candidate| candidate.id() == node.id())
}

impl<'a> Fingerprinter<'a> {
    pub(super) fn visit_interior(&mut self, node: Node, text: &str, hashers: Hashers) -> Shape {
        let mut interior = Interior::new(node, hashers, self.lang, self.contracts > 0);
        let contract = implements_contract(node);
        self.contracts += usize::from(contract);
        let params_before = self.params.len();
        self.push_params(node);
        let mut cursor = node.walk();
        // Comments are extras, and skipping them means a copy with its
        // comments edited still matches.
        for child in node
            .children(&mut cursor)
            .filter(|c| !c.is_extra() && !self.lang.is_test_item(*c, self.source))
        {
            let shape = self.visit(child);
            self.add_child(&mut interior, child, shape);
        }
        self.mark_pass_through(&mut interior);
        self.params.truncate(params_before);
        self.contracts -= usize::from(contract);

        self.show_qualified_name(node, text);
        if let Some(run) = interior.clauses.take() {
            self.record_clauses(run);
        }
        for run in mem::take(&mut interior.filters) {
            self.record_filters(&run);
        }
        interior.hash_key_holding_data(self.source);
        interior.hash_sql_builder_names();
        interior.hash_arm_delegation();
        self.hash_names_list(&mut interior);
        interior.into_shape()
    }

    fn push_params(&mut self, node: Node) {
        if let Some(parameters) = node.child_by_field_name("parameters") {
            let mut names = Vec::new();
            self.leaves(parameters, &mut |is_name, text| {
                if is_name {
                    names.push(text);
                }
            });
            self.params.extend(names);
        }
    }

    fn add_child<'t>(&mut self, interior: &mut Interior<'t>, child: Node<'t>, shape: Shape)
    where
        'a: 't,
    {
        // Like a match's patterns, what clauses dispatch on tells the
        // module around them apart too.
        if let Some(values) = self.add_clause(&mut interior.clauses, child, &shape) {
            interior.hashers.hash(values);
        }
        interior.add_totals(child, &shape);
        self.add_inert_tokens(interior, child, &shape);
        self.add_arm(interior, child, &shape);
        if is_node(interior.key, child) {
            interior.key_values = Some(shape.values);
        }
        if is_node(interior.value, child) {
            interior.value_is_data = shape.values.is_data();
        }
        if self.lang.identifiers().contains(&child.kind()) {
            interior
                .names
                .push(child.utf8_text(self.source).unwrap_or_default());
        }
        self.add_filter(interior, child, shape);
    }

    fn add_inert_tokens(&self, interior: &mut Interior, child: Node, shape: &Shape) {
        if is_node(interior.callee, child) && self.has_call(child) {
            interior.callee_drift = shape.tokens - shape.inert_tokens;
        }
        if interior
            .checked
            .iter()
            .any(|checked| is_node(*checked, child))
        {
            interior.inert_tokens += shape.tokens;
        } else {
            interior.inert_tokens += shape.inert_tokens;
        }
        if is_node(interior.body, child) && shape.values.is_data() {
            interior.inert_tokens += shape.tokens - shape.inert_tokens;
        }
    }

    fn add_arm(&self, interior: &mut Interior, child: Node, shape: &Shape) {
        // Matching another enum's variants dispatches on something else,
        // so two lookup tables of the same shape aren't copies. The match
        // compares its arms' patterns rather than each arm, so arms with
        // the same body in one match are still copies of each other.
        if let Some(words) = shape.pattern {
            interior.hashers.hash(words);
        }
        interior.arms_delegate_to.extend(shape.delegates);
        if is_node(interior.pattern, child) {
            let (matched, method) = self.read_arm(interior.node, child);
            interior.pattern_matches = Some(matched);
            interior.delegates = method;
        }
    }

    fn add_filter<'t>(&self, interior: &mut Interior<'t>, child: Node<'t>, shape: Shape) {
        if self.lang.filters_rows(child, self.source) {
            interior.filters.last_mut().unwrap().push((child, shape));
        } else if child.is_named() && interior.filters.last().is_some_and(|run| !run.is_empty()) {
            interior.filters.push(Vec::new());
        }
    }

    fn mark_pass_through(&self, interior: &mut Interior) {
        // A call passing the function's own parameters straight through, like
        // `(**self).matched(searcher, mat)`, has nothing to get wrong. What
        // it's called on still can, when that's a chain of other calls.
        if self.passes_params_through(interior.node) {
            interior.inert_tokens = interior.tokens - interior.callee_drift;
        }
        // The compiler checks a struct's fields are all set, so one filled
        // from parameters as they are has nothing else to get wrong.
        if self
            .lang
            .builds_from(interior.node, self.source, &self.params)
        {
            interior.inert_tokens = interior.tokens;
        }
    }

    // A name read alone can be ambiguous, so one qualified by another,
    // like `Dates.month`, is shown with it.
    fn show_qualified_name(&mut self, node: Node, text: &str) {
        let mut cursor = node.walk();
        if node.named_child_count() == 2
            && node
                .named_children(&mut cursor)
                .all(|child| child.child_count() == 0)
            && !text.contains(char::is_whitespace)
        {
            for shown in self
                .leaves
                .iter_mut()
                .rev()
                .take_while(|shown| shown.start >= node.start_byte())
            {
                *shown = node.byte_range();
            }
        }
    }

    // A list of names is what it lists, like a union of types. Short lists
    // like a call's arguments are renamed along with the code around them,
    // so only lists big enough to be reported on their own count.
    fn hash_names_list(&self, interior: &mut Interior) {
        if interior.names_list && interior.tokens >= MIN_TOKENS {
            self.leaves(interior.node, &mut |_, name| {
                interior.hashers.hash(name);
            });
        }
    }
}

// A Rust `impl Trait for Type`, or a TypeScript class that `implements` an
// interface.
fn implements_contract(node: Node) -> bool {
    let mut cursor = node.walk();
    node.child_by_field_name("trait").is_some()
        || node
            .children(&mut cursor)
            .filter(|child| child.kind() == "class_heritage")
            .any(|heritage| {
                let mut cursor = heritage.walk();
                let clauses: Vec<_> = heritage.children(&mut cursor).collect();
                clauses
                    .iter()
                    .any(|clause| clause.kind() == "implements_clause")
            })
}
