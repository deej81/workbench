use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem;
use std::ops::Range;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser};

use super::namesakes::Definition;
use super::sql::is_sql;
use super::values::{key_and_value, Values};
use super::{Group, Leaves, Location};
use crate::config;
use crate::language::{self, Language};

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

struct Shape {
    hash: u64,
    /// Like `hash`, but with literal values included.
    with_values: u64,
    tokens: usize,
    nodes: usize,
    values: Values,
    /// A SQL literal.
    sql: bool,
    /// Has a SQL literal as a direct child, like a call's arguments.
    passes_sql: bool,
    /// What a match arm's pattern matches, for the match to compare.
    pattern: Option<u64>,
    /// The method a match arm delegates to, for the match to compare.
    delegates: Option<u64>,
    /// Only names and punctuation, or a list of them nested in itself, like
    /// the union `A | B | C`, which parses as `(A | B) | C`.
    names_list: bool,
    /// Tokens that can't drift apart between copies: signatures and types the
    /// compiler checks, values-only bodies, and calls passing parameters
    /// straight through.
    inert_tokens: usize,
}

impl Shape {
    /// The hash copies of this are grouped by.
    fn copy_hash(&self) -> u64 {
        // Data with different values isn't a copy.
        if self.values.mostly() {
            self.with_values
        } else {
            self.hash
        }
    }

    fn leaf(node: Node, text: &str, hashers: Hashers, literal: bool) -> Shape {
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

/// Copies mostly of signatures, types and pass-through calls have little that
/// could drift apart, so they aren't worth reporting.
fn worth_reporting(min_tokens: usize, tokens: usize, inert_tokens: usize) -> bool {
    tokens >= min_tokens && (tokens - inert_tokens) * 100 >= tokens * config::DUPES_DRIFT_PERCENT
}

/// The hashers for `Shape`'s `hash` and `with_values`, which see the same
/// structure, so copies are found the same way whether values count or not.
struct Hashers {
    hasher: DefaultHasher,
    with_values: DefaultHasher,
}

impl Hashers {
    fn new() -> Self {
        Hashers {
            hasher: DefaultHasher::new(),
            with_values: DefaultHasher::new(),
        }
    }

    fn hash(&mut self, value: impl Hash) {
        value.hash(&mut self.hasher);
        value.hash(&mut self.with_values);
    }
}

/// Clauses in a row of one function, compared as a whole because each is
/// often too small to report alone.
struct Clauses<'t> {
    name: &'t str,
    first: Node<'t>,
    last: Node<'t>,
    count: usize,
    hasher: DefaultHasher,
    tokens: usize,
    inert_tokens: usize,
    nodes: usize,
}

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
        let kind = node.kind();
        let (key, value) = key_and_value(node);
        Interior {
            node,
            hashers,
            // Grammars name a function's parts with these fields. Loops and
            // classes have a body but no parameters.
            body: node
                .child_by_field_name("parameters")
                .and_then(|_| node.child_by_field_name("body")),
            pattern: lang
                .patterns()
                .iter()
                .find(|(pattern_kind, _)| *pattern_kind == kind)
                .and_then(|(_, field)| node.child_by_field_name(field)),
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

fn is_node(candidate: Option<Node>, node: Node) -> bool {
    candidate.is_some_and(|candidate| candidate.id() == node.id())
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

    fn visit_interior(&mut self, node: Node, text: &str, hashers: Hashers) -> Shape {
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
        if is_node(interior.body, child) && shape.values.is_data() {
            interior.inert_tokens += shape.tokens - shape.inert_tokens;
        }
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

    /// Adds `clause` to the run of clauses it continues, or starts a new run,
    /// recording the run it ends. Returns the values the clause's head
    /// dispatches on, for the code around it to compare.
    fn add_clause<'t>(
        &mut self,
        run: &mut Option<Clauses<'t>>,
        clause: Node<'t>,
        shape: &Shape,
    ) -> Option<u64>
    where
        'a: 't,
    {
        let head = self.lang.clause(clause, self.source);
        let continues = run
            .as_ref()
            .zip(head)
            .is_some_and(|(run, (name, _))| run.name == name);
        if !continues {
            if let Some(ended) = run.take() {
                self.record_clauses(ended);
            }
            *run = head.map(|(name, _)| {
                let mut hasher = DefaultHasher::new();
                "clauses".hash(&mut hasher);
                Clauses {
                    name,
                    first: clause,
                    last: clause,
                    count: 0,
                    hasher,
                    tokens: 0,
                    inert_tokens: 0,
                    nodes: 0,
                }
            });
        }
        let (run, (_, params)) = run.as_mut().zip(head)?;
        run.last = clause;
        run.count += 1;
        run.tokens += shape.tokens;
        run.inert_tokens += shape.inert_tokens;
        run.nodes += shape.nodes;
        shape.copy_hash().hash(&mut run.hasher);
        // A value in a clause's head, like `:quiet`, picks which clause runs,
        // so functions dispatching on other values aren't copies. Keys being
        // destructured, like `billing:` in `%Order{billing: fields}`, only
        // name a field, and a renamed copy would rename them.
        let mut values = DefaultHasher::new();
        if let Some(params) = params {
            self.hash_values(params, &mut values);
        }
        let values = values.finish();
        values.hash(&mut run.hasher);
        Some(values)
    }

    /// Hashes the values under `node`, except keys.
    fn hash_values(&self, node: Node, hasher: &mut DefaultHasher) {
        let is_key = node
            .parent()
            .and_then(|parent| parent.child_by_field_name("key"))
            .is_some_and(|key| key.id() == node.id());
        if is_key {
            return;
        }
        if self.lang.literals().contains(&node.kind()) {
            node.utf8_text(self.source).unwrap_or_default().hash(hasher);
            return;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor).filter(|c| !c.is_extra()) {
            self.hash_values(child, hasher);
        }
    }

    fn record_clauses(&mut self, run: Clauses) {
        // A lone clause is found as a copy by itself, just the same.
        let reported = worth_reporting(MIN_TOKENS, run.tokens, run.inert_tokens);
        if run.count > 1 && reported {
            self.record(run.hasher.finish(), run.nodes, run.first, run.last);
        }
        if self.lang.private_function(run.first, self.source).is_some() {
            self.define(run.name, run.hasher.finish(), reported, run.first, run.last);
        }
    }

    /// Records each run of `filters` in a row, so the same check, like a join
    /// to the user's own records, is found inside queries that differ around
    /// it. Values are compared, as they are in SQL, since they pick the rows.
    fn record_filters(&mut self, filters: &[(Node, Shape)]) {
        for start in 0..filters.len() {
            let mut hasher = DefaultHasher::new();
            "filters".hash(&mut hasher);
            let (mut tokens, mut inert_tokens, mut nodes) = (0, 0, 0);
            for (end, (_, shape)) in filters.iter().enumerate().skip(start) {
                shape.with_values.hash(&mut hasher);
                tokens += shape.tokens;
                inert_tokens += shape.inert_tokens;
                nodes += shape.nodes;
                if worth_reporting(FILTER_MIN_TOKENS, tokens, inert_tokens) {
                    self.record(hasher.finish(), nodes, filters[start].0, filters[end].0);
                }
            }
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
