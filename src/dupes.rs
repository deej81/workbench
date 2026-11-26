use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser};

use crate::config;
use crate::files;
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

// Enough to judge whether copies do the same thing, without big groups costing
// many tokens.
const MAX_DIFFERENCES: usize = 3;
const MAX_NAME_CHARS: usize = 40;

#[derive(Clone)]
pub struct Location {
    pub path: PathBuf,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    bytes: Range<usize>,
    /// Indexes into its file's names and values.
    leaves: Range<usize>,
}

#[derive(Clone)]
pub struct Group {
    pub copies: Vec<Location>,
    /// The same for every copy, wherever and whenever it appears, so groups can
    /// be matched between commits.
    pub fingerprint: u64,
    /// The names and values that differ between copies, one entry per place
    /// with the distinct texts in copy order, each pairing listed once.
    pub differences: Vec<Vec<String>>,
    nodes: usize,
}

impl Group {
    // The shortest copy, so reformatting one copy doesn't inflate the count.
    pub fn lines(&self) -> usize {
        self.copies
            .iter()
            .map(|copy| copy.lines.end() - copy.lines.start() + 1)
            .min()
            .unwrap_or(0)
    }

    pub fn duplicated_lines(&self) -> usize {
        self.lines() * (self.copies.len() - 1)
    }

    fn spans_files(&self) -> bool {
        self.copies
            .iter()
            .any(|copy| copy.path != self.copies[0].path)
    }
}

/// A line saying where copies differ, since matching ignores names and values.
pub fn describe_differences(differences: &[Vec<String>]) -> String {
    if differences.is_empty() {
        return "identical".to_string();
    }
    let mut shown: Vec<String> = differences
        .iter()
        .take(MAX_DIFFERENCES)
        .map(|texts| {
            let mut text = texts[..texts.len().min(MAX_DIFFERENCES)].join(" / ");
            if texts.len() > MAX_DIFFERENCES {
                text.push_str(" / …");
            }
            text
        })
        .collect();
    if differences.len() > MAX_DIFFERENCES {
        shown.push(format!("+{} more", differences.len() - MAX_DIFFERENCES));
    }
    format!("differs in: {}", shown.join(", "))
}

/// Groups of structurally identical code in the working tree, those spanning
/// several files first, then those with the most duplicated lines.
pub fn find(root: &Path) -> io::Result<Vec<Group>> {
    Ok(group(files::walk(root, files::Check::Dupes)?.filter_map(
        |path| {
            let source = fs::read(root.join(&path)).ok()?;
            Some((path, source))
        },
    )))
}

/// How many times each structure appears, including single copies and copies
/// nested inside bigger ones, so a group can be compared with how much of it
/// already existed even where it wasn't reported as its own group.
pub fn copies_by_fingerprint(
    files: impl Iterator<Item = (PathBuf, Vec<u8>)>,
) -> HashMap<u64, usize> {
    fingerprint(files)
        .0
        .into_iter()
        .map(|(hash, group)| (hash, group.copies.len()))
        .collect()
}

fn group(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> Vec<Group> {
    let (found, leaves) = fingerprint(files);
    let mut groups: Vec<Group> = found
        .into_values()
        .filter(|group| group.copies.len() > 1)
        .collect();
    // Largest first, so enclosing copies are kept before what they enclose. A
    // group survives if any copy lies outside them, because that copy is
    // duplication the enclosing group doesn't already show.
    groups.sort_by_key(|group| Reverse(group.nodes));
    let mut kept: HashMap<PathBuf, Vec<Range<usize>>> = HashMap::new();
    groups.retain(|group| {
        let nested = group.copies.iter().all(|copy| {
            kept.get(&copy.path).is_some_and(|ranges| {
                ranges
                    .iter()
                    .any(|r| r.start <= copy.bytes.start && copy.bytes.end <= r.end)
            })
        });
        if !nested {
            for copy in &group.copies {
                kept.entry(copy.path.clone())
                    .or_default()
                    .push(copy.bytes.clone());
            }
        }
        !nested
    });

    for group in &mut groups {
        group.copies.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then(a.lines.start().cmp(b.lines.start()))
        });
        group.differences = differences(&group.copies, &leaves);
    }
    // Copies across files are what sharing code would remove, while copies in
    // one file are often kept side by side on purpose. Ties are broken by
    // location so the order is deterministic.
    groups.sort_by(|a, b| {
        b.spans_files()
            .cmp(&a.spans_files())
            .then(b.duplicated_lines().cmp(&a.duplicated_lines()))
            .then_with(|| a.copies[0].path.cmp(&b.copies[0].path))
            .then(a.copies[0].lines.start().cmp(b.copies[0].lines.start()))
    });
    groups
}

fn differences(copies: &[Location], leaves: &HashMap<PathBuf, Leaves>) -> Vec<Vec<String>> {
    let copies: Vec<(&[u8], &[Range<usize>])> = copies
        .iter()
        .map(|copy| {
            let file = &leaves[&copy.path];
            (file.source.as_slice(), &file.shown[copy.leaves.clone()])
        })
        .collect();
    let places = copies
        .iter()
        .map(|(_, shown)| shown.len())
        .min()
        .unwrap_or(0);
    let mut differences: Vec<Vec<String>> = Vec::new();
    for place in 0..places {
        let mut texts: Vec<String> = Vec::new();
        for (source, shown) in &copies {
            let text = shown_text(&source[shown[place].clone()]);
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        if texts.len() > 1 && !differences.contains(&texts) {
            differences.push(texts);
        }
    }
    differences
}

/// A file's names and values, in order, as the bytes shown where copies
/// differ.
struct Leaves {
    source: Vec<u8>,
    shown: Vec<Range<usize>>,
}

/// Copies by hash, and the names and values in each file.
type Fingerprints = (HashMap<u64, Group>, HashMap<PathBuf, Leaves>);

fn fingerprint(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> Fingerprints {
    let mut found: HashMap<u64, Group> = HashMap::new();
    let mut leaves = HashMap::new();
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
            params: Vec::new(),
            contracts: 0,
            leaves: Vec::new(),
            leaf_starts: Vec::new(),
        };
        fingerprinter.visit(tree.root_node());
        let shown = fingerprinter.leaves;
        leaves.insert(path, Leaves { source, shown });
    }
    (found, leaves)
}

struct Fingerprinter<'a> {
    lang: &'a dyn Language,
    source: &'a [u8],
    path: &'a Path,
    found: &'a mut HashMap<u64, Group>,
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
    bytes: usize,
    literal_bytes: usize,
    /// A SQL literal.
    sql: bool,
    /// Has a SQL literal as a direct child, like a call's arguments.
    passes_sql: bool,
    /// Every named leaf is a literal. Punctuation and keywords are unnamed.
    values_only: bool,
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
        // Mostly values means data, and data with different values isn't a copy.
        if self.literal_bytes * 100 >= self.bytes * config::DUPES_LITERAL_PERCENT {
            self.with_values
        } else {
            self.hash
        }
    }
}

/// Copies mostly of signatures, types and pass-through calls have little that
/// could drift apart, so they aren't worth reporting.
fn worth_reporting(min_tokens: usize, tokens: usize, inert_tokens: usize) -> bool {
    tokens >= min_tokens && (tokens - inert_tokens) * 100 >= tokens * config::DUPES_DRIFT_PERCENT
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

impl<'a> Fingerprinter<'a> {
    fn visit(&mut self, node: Node) -> Shape {
        let kind = node.kind();
        let mut hasher = DefaultHasher::new();
        kind.hash(&mut hasher);
        let text = node.utf8_text(self.source).unwrap_or_default();
        let leaf = |hasher: DefaultHasher, with_values: DefaultHasher, literal_bytes| Shape {
            hash: hasher.finish(),
            with_values: with_values.finish(),
            tokens: 1,
            nodes: 1,
            bytes: text.len(),
            literal_bytes,
            sql: false,
            passes_sql: false,
            values_only: !node.is_named(),
            pattern: None,
            delegates: None,
            names_list: !node.is_named(),
            inert_tokens: 0,
        };

        let is_name = self.lang.identifiers().contains(&kind);
        if is_name || self.lang.literals().contains(&kind) {
            self.leaves.push(node.byte_range());
            self.leaf_starts.push(node.start_byte());
        }
        if is_name {
            if self.lang.keywords().contains(&text) {
                text.hash(&mut hasher);
            }
            let mut shape = leaf(hasher.clone(), hasher, 0);
            shape.names_list = true;
            return shape;
        }
        if self.lang.literals().contains(&kind) {
            let mut with_values = hasher.clone();
            text.split_whitespace()
                .for_each(|word| word.hash(&mut with_values));
            // A query is what a database call does, so two calls running
            // different queries aren't copies.
            let sql = is_sql(text);
            if sql {
                hasher = with_values.clone();
            }
            let mut shape = leaf(hasher, with_values, text.len());
            shape.sql = sql;
            shape.values_only = true;
            return shape;
        }
        if node.child_count() == 0 {
            return leaf(hasher.clone(), hasher, 0);
        }

        let mut with_values = hasher.clone();
        let mut tokens = 0;
        let mut nodes = 1;
        let mut bytes = 0;
        let mut literal_bytes = 0;
        let mut names = Vec::new();
        let mut passes_sql = false;
        let mut calls_sql = false;
        let mut values_only = true;
        let mut pattern_matches = None;
        let mut delegates = None;
        let mut arms_delegate_to = Vec::new();
        let mut names_list = true;
        let mut clauses = None;
        let mut filters = vec![Vec::new()];
        // Grammars name a function's parts with these fields. Loops and
        // classes have a body but no parameters.
        let body = node
            .child_by_field_name("parameters")
            .and_then(|_| node.child_by_field_name("body"));
        let pattern = self
            .lang
            .patterns()
            .iter()
            .find(|(pattern_kind, _)| *pattern_kind == kind)
            .and_then(|(_, field)| node.child_by_field_name(field));
        let value = node.child_by_field_name("value");
        let key = value.and_then(|_| node.child_by_field_name("key"));
        let mut key_bytes = 0;
        let mut value_is_data = false;
        let mut inert_tokens = 0;
        // A trait or interface fixes the signatures implementing it, so the
        // compiler keeps copies of them in step. Elsewhere they can drift.
        let checked = ["parameters", "return_type", "type_parameters", "type"].map(|field| {
            node.child_by_field_name(field)
                .filter(|_| self.contracts > 0)
        });
        let contract = implements_contract(node);
        self.contracts += usize::from(contract);
        let callee = node
            .child_by_field_name("function")
            .or_else(|| node.child_by_field_name("target"));
        let mut callee_drift = 0;
        let params_before = self.params.len();
        if let Some(parameters) = node.child_by_field_name("parameters") {
            let mut names = Vec::new();
            self.leaves(parameters, &mut |is_name, text| {
                if is_name {
                    names.push(text);
                }
            });
            self.params.extend(names);
        }
        let mut cursor = node.walk();
        // Comments are extras, and skipping them means a copy with its
        // comments edited still matches.
        for child in node
            .children(&mut cursor)
            .filter(|c| !c.is_extra() && !self.lang.is_test_item(*c, self.source))
        {
            let shape = self.visit(child);
            // Like a match's patterns, what clauses dispatch on tells the
            // module around them apart too.
            if let Some(values) = self.add_clause(&mut clauses, child, &shape) {
                values.hash(&mut hasher);
                values.hash(&mut with_values);
            }
            shape.hash.hash(&mut hasher);
            shape.with_values.hash(&mut with_values);
            tokens += shape.tokens;
            nodes += shape.nodes;
            bytes += shape.bytes;
            literal_bytes += shape.literal_bytes;
            passes_sql |= shape.sql;
            calls_sql |= shape.passes_sql;
            values_only &= shape.values_only;
            names_list &= shape.names_list && (shape.nodes == 1 || child.kind() == kind);
            if callee.is_some_and(|callee| callee.id() == child.id()) && self.has_call(child) {
                callee_drift = shape.tokens - shape.inert_tokens;
            }
            if checked
                .iter()
                .flatten()
                .any(|checked| checked.id() == child.id())
            {
                inert_tokens += shape.tokens;
            } else {
                inert_tokens += shape.inert_tokens;
            }
            // Matching another enum's variants dispatches on something else,
            // so two lookup tables of the same shape aren't copies. The match
            // compares its arms' patterns rather than each arm, so arms with
            // the same body in one match are still copies of each other.
            if let Some(words) = shape.pattern {
                words.hash(&mut hasher);
                words.hash(&mut with_values);
            }
            arms_delegate_to.extend(shape.delegates);
            if pattern.is_some_and(|pattern| pattern.id() == child.id()) {
                let (matched, method) = self.read_arm(node, child);
                pattern_matches = Some(matched);
                delegates = method;
            }
            if body.is_some_and(|body| body.id() == child.id())
                && shape.values_only
                && shape.literal_bytes > 0
            {
                inert_tokens += shape.tokens - shape.inert_tokens;
            }
            if key.is_some_and(|key| key.id() == child.id()) {
                key_bytes = shape.bytes;
            }
            if value.is_some_and(|value| value.id() == child.id()) {
                value_is_data = shape.values_only && shape.literal_bytes > 0;
            }
            if self.lang.identifiers().contains(&child.kind()) {
                names.push(child.utf8_text(self.source).unwrap_or_default());
            }
            if self.lang.filters_rows(child, self.source) {
                filters.last_mut().unwrap().push((child, shape));
            } else if child.is_named() && filters.last().is_some_and(|run| !run.is_empty()) {
                filters.push(Vec::new());
            }
        }
        // A call passing the function's own parameters straight through, like
        // `(**self).matched(searcher, mat)`, has nothing to get wrong. What
        // it's called on still can, when that's a chain of other calls.
        if self.passes_params_through(node) {
            inert_tokens = tokens - callee_drift;
        }
        // The compiler checks a struct's fields are all set, so one filled
        // from parameters as they are has nothing else to get wrong.
        if self.lang.builds_from(node, self.source, &self.params) {
            inert_tokens = tokens;
        }
        self.params.truncate(params_before);
        self.contracts -= usize::from(contract);
        // A name read alone can be ambiguous, so one qualified by another,
        // like `Dates.month`, is shown with it.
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
        if let Some(run) = clauses {
            self.record_clauses(run);
        }
        for run in filters {
            self.record_filters(&run);
        }
        // A key holding a value is a row of data, like `unit: "Zeichen"`, so
        // the key counts as data too. A key holding code stays structure. The
        // key still names a setting, like `validate_unique: false`, and code
        // setting other options does something else, so it's compared even
        // where values aren't.
        if let Some(key) = key.filter(|_| value_is_data) {
            literal_bytes += key_bytes;
            values_only = true;
            let name = key.utf8_text(self.source).unwrap_or_default();
            name.hash(&mut hasher);
            name.hash(&mut with_values);
        }
        // A query builder like `select_orders!("WHERE o.id = ?")` picks the
        // table by its name, so the same clause on another table is another
        // query.
        if calls_sql {
            names.hash(&mut hasher);
            names.hash(&mut with_values);
        }
        // A match whose arms each pass the call to the variant inside, like
        // `Disk(x) => x.path()`, is what it delegates to. One arm doing so,
        // like `fn item -> item.price`, is just a renamable function.
        arms_delegate_to.sort_unstable();
        for pair in arms_delegate_to
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
        {
            pair[0].hash(&mut hasher);
            pair[0].hash(&mut with_values);
        }
        // A list of names is what it lists, like a union of types. Short lists
        // like a call's arguments are renamed along with the code around them,
        // so only lists big enough to be reported on their own count.
        if names_list && tokens >= MIN_TOKENS {
            self.leaves(node, &mut |_, name| {
                name.hash(&mut hasher);
                name.hash(&mut with_values);
            });
        }
        let shape = Shape {
            hash: hasher.finish(),
            with_values: with_values.finish(),
            tokens,
            nodes,
            bytes,
            literal_bytes,
            sql: false,
            passes_sql,
            values_only,
            pattern: pattern_matches,
            delegates,
            names_list,
            inert_tokens,
        };
        if worth_reporting(MIN_TOKENS, tokens, inert_tokens) {
            self.record(shape.copy_hash(), nodes, node, node);
        }
        shape
    }

    /// Records a copy running from `first` to `last`.
    fn record(&mut self, hash: u64, nodes: usize, first: Node, last: Node) {
        let group = self.found.entry(hash).or_insert_with(|| Group {
            copies: Vec::new(),
            fingerprint: hash,
            differences: Vec::new(),
            nodes,
        });
        let end = last.end_position();
        // A node ending at column 0 ends with a newline, such as a whole
        // file, so its last line is the one before.
        let last_line = if end.column == 0 {
            end.row
        } else {
            end.row + 1
        };
        group.copies.push(Location {
            path: self.path.to_path_buf(),
            lines: first.start_position().row + 1..=last_line,
            bytes: first.start_byte()..last.end_byte(),
            leaves: self
                .leaf_starts
                .partition_point(|&start| start < first.start_byte())
                ..self
                    .leaf_starts
                    .partition_point(|&start| start < last.end_byte()),
        });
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
        if run.count > 1 && worth_reporting(MIN_TOKENS, run.tokens, run.inert_tokens) {
            self.record(run.hasher.finish(), run.nodes, run.first, run.last);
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

// Literals are compared by their words, so reformatting one doesn't show as a
// difference.
fn shown_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match text.char_indices().nth(MAX_NAME_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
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

// Each statement needs its second keyword too, so prose like "Update branch"
// and Elixir atoms like `:delete_all` aren't taken for queries.
fn is_sql(text: &str) -> bool {
    if is_sql_clause(text) {
        return true;
    }
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .map(str::to_ascii_lowercase)
        .collect();
    let has = |word: &str| words.iter().any(|w| w == word);
    [
        ("select", "from"),
        ("insert", "into"),
        ("update", "set"),
        ("delete", "from"),
    ]
    .iter()
    .any(|(verb, clause)| has(verb) && has(clause))
}

// Query builders and macros like `select_agents!("WHERE a.id = ?")` take only
// the clauses that differ. The keyword must be uppercase, so prose starting
// "Where" isn't taken for one.
fn is_sql_clause(text: &str) -> bool {
    let text = text.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    [
        "WHERE ",
        "JOIN ",
        "LEFT JOIN ",
        "INNER JOIN ",
        "ORDER BY ",
        "GROUP BY ",
    ]
    .iter()
    .any(|clause| text.starts_with(clause))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_in(files: &[(&str, &str)]) -> Vec<Vec<String>> {
        let files = files
            .iter()
            .map(|(path, source)| (PathBuf::from(path), source.as_bytes().to_vec()));
        group(files)
            .into_iter()
            .map(|group| {
                group
                    .copies
                    .iter()
                    .map(|copy| {
                        let (start, end) = (copy.lines.start(), copy.lines.end());
                        format!("{}:{start}-{end}", copy.path.display())
                    })
                    .collect()
            })
            .collect()
    }

    /// `renamed` must differ from `original` only in names and values, and
    /// `different` must differ in structure.
    fn check(ext: &str, original: &str, renamed: &str, different: &str) {
        let a = format!("a.{ext}");
        let b = format!("b.{ext}");
        let lines = original.trim_end().lines().count();

        // Only the outermost match is reported, not the function body inside it.
        assert_eq!(
            find_in(&[(&a, original), (&b, renamed)]),
            [[format!("{a}:1-{lines}"), format!("{b}:1-{lines}")]],
            "renamed copy"
        );
        assert!(
            find_in(&[(&a, original), (&b, different)]).is_empty(),
            "structurally different"
        );
    }

    const RUST_ORIGINAL: &str = r#"fn total(items: &[Item]) -> u32 {
    let mut sum = 0;
    for item in items {
        if item.active {
            sum += item.price * item.quantity;
        }
    }
    if sum > 100 {
        log("discount applied");
        sum -= 10;
    }
    sum
}
"#;

    #[test]
    fn rust() {
        check(
            "rs",
            RUST_ORIGINAL,
            r#"fn weight(parcels: &[Parcel]) -> u64 {
    let mut kg = 1;
    for p in parcels {
        if p.sent {
            kg += p.mass * p.count;
        }
    }
    if kg > 20 {
        warn("heavy");
        kg -= 2;
    }
    kg
}
"#,
            r#"fn total(items: &[Item]) -> u32 {
    let mut sum = 0;
    for item in items {
        if !item.active {
            continue;
        }
        sum += item.price * item.quantity;
    }
    if sum > 100 {
        log("discount applied");
        sum -= 10;
    }
    sum
}
"#,
        );
    }

    const TS_ORIGINAL: &str = r#"export function total(items: Item[]): number {
  let sum = 0;
  for (const item of items) {
    if (item.active) {
      sum += item.price * item.quantity;
    }
  }
  if (sum > 100) {
    console.log("discount applied");
    sum -= 10;
  }
  return sum;
}
"#;

    #[test]
    fn typescript() {
        check(
            "ts",
            TS_ORIGINAL,
            r#"export function weight(parcels: Parcel[]): number {
  let kg = 1;
  for (const p of parcels) {
    if (p.sent) {
      kg += p.mass * p.count;
    }
  }
  if (kg > 20) {
    logger.warn("heavy");
    kg -= 2;
  }
  return kg;
}
"#,
            r#"export function total(items: Item[]): number {
  let sum = 0;
  for (const item of items) {
    if (!item.active) continue;
    sum += item.price * item.quantity;
  }
  if (sum > 100) {
    console.log("discount applied");
    sum -= 10;
  }
  return sum;
}
"#,
        );
    }

    #[test]
    fn tsx() {
        check(
            "tsx",
            r#"export function ItemList({ items, title }: Props) {
  return (
    <section className="items">
      <h2>{title}</h2>
      <ul>
        {items.map((item) => (
          <li key={item.id} className={item.active ? "on" : "off"}>
            {item.name}
          </li>
        ))}
      </ul>
    </section>
  );
}
"#,
            r#"export function Parcels({ parcels, heading }: ParcelProps) {
  return (
    <section className="parcels">
      <h2>{heading}</h2>
      <ul>
        {parcels.map((p) => (
          <li key={p.ref} className={p.sent ? "sent" : "held"}>
            {p.label}
          </li>
        ))}
      </ul>
    </section>
  );
}
"#,
            r#"export function ItemList({ items, title }: Props) {
  return (
    <section className="items">
      <h2>{title}</h2>
      <ol>
        {items.filter((item) => item.active).map((item) => (
          <li key={item.id}>{item.name}</li>
        ))}
      </ol>
    </section>
  );
}
"#,
        );
    }

    const JS_ORIGINAL: &str = r#"export function total(items) {
  let sum = 0;
  for (const item of items) {
    if (item.active) {
      sum += item.price * item.quantity;
    }
  }
  if (sum > 100) {
    console.log("discount applied");
    sum -= 10;
  }
  return sum;
}
"#;

    #[test]
    fn javascript() {
        check(
            "js",
            JS_ORIGINAL,
            r#"export function weight(parcels) {
  let kg = 1;
  for (const p of parcels) {
    if (p.sent) {
      kg += p.mass * p.count;
    }
  }
  if (kg > 20) {
    logger.warn("heavy");
    kg -= 2;
  }
  return kg;
}
"#,
            r#"export function total(items) {
  let sum = 0;
  for (const item of items) {
    if (!item.active) continue;
    sum += item.price * item.quantity;
  }
  if (sum > 100) {
    console.log("discount applied");
    sum -= 10;
  }
  return sum;
}
"#,
        );
    }

    const ELIXIR_ORIGINAL: &str = r#"defmodule Cart do
  def total(items) do
    sum =
      items
      |> Enum.filter(fn item -> item.active end)
      |> Enum.map(fn item -> item.price * item.quantity end)
      |> Enum.sum()

    if sum > 100 do
      Logger.info("discount applied")
      sum - 10
    else
      sum
    end
  end
end
"#;

    #[test]
    fn elixir() {
        check(
            "ex",
            ELIXIR_ORIGINAL,
            r#"defmodule Shipping do
  def weight(parcels) do
    kg =
      parcels
      |> Stream.reject(fn p -> p.held end)
      |> Stream.map(fn p -> p.mass * p.count end)
      |> Enum.sum()

    if kg > 20 do
      Logger.warning("heavy")
      kg - 2
    else
      kg
    end
  end
end
"#,
            r#"defmodule Cart do
  def total(items) do
    sum =
      items
      |> Enum.filter(fn item -> item.active end)
      |> Enum.sum_by(fn item -> item.price * item.quantity end)

    if sum > 100 do
      Logger.info("discount applied")
      sum - 10
    else
      sum
    end
  end
end
"#,
        );
    }

    #[test]
    fn elixir_keywords_are_structure() {
        let unless = ELIXIR_ORIGINAL.replace("if sum", "unless sum");
        assert!(find_in(&[("a.ex", ELIXIR_ORIGINAL), ("b.ex", &unless)]).is_empty());
    }

    #[test]
    fn different_sql_queries_are_not_copies() {
        let query = r#"async fn set_dir(pool: &Pool, id: i64, dir: &str) -> Result<()> {
    sqlx::query("UPDATE agents SET work_dir = ? WHERE id = ?")
        .bind(dir)
        .bind(id)
        .bind(1)
        .execute(pool)
        .await?;
    Ok(())
}
"#;
        let other = query.replace("UPDATE agents SET work_dir", "DELETE FROM pairing WHERE");
        let reformatted = query.replace("SET work_dir", "SET\n        work_dir");
        assert!(find_in(&[("a.rs", query), ("b.rs", &other)]).is_empty());
        assert_eq!(find_in(&[("a.rs", query), ("b.rs", &reformatted)]).len(), 1);
    }

    #[test]
    fn data_with_different_values_is_not_a_copy() {
        let entry = r#"const REPLY: Question = Question {
    key: "reply",
    applies: always,
    instructions: "Does the new event need a reply from gizmo on GitHub now?",
    yes: "Someone asked a question or reported a problem that deserves an answer",
    no: "No reply is needed: people are talking among themselves",
    column: "Reply",
    stat: "Would reply",
    yes_label: "reply",
    no_label: "no reply",
    badge: "badge-warning",
    text: "text-warning",
};
"#;
        let other = entry
            .replace("REPLY", "DISPATCH")
            .replace("reply", "dispatch")
            .replace(
                "Does the new event",
                "Should an agent be dispatched for this issue",
            )
            .replace("warning", "secondary");
        assert!(find_in(&[("a.rs", entry), ("b.rs", &other)]).is_empty());
        assert_eq!(find_in(&[("a.rs", entry), ("b.rs", entry)]).len(), 1);
    }

    // Copies side by side in one file are often deliberate, while copies in
    // separate files are what sharing code removes.
    #[test]
    fn copies_across_files_rank_first() {
        let same_file = TS_ORIGINAL.repeat(3);
        assert_eq!(
            find_in(&[
                ("a.rs", RUST_ORIGINAL),
                ("b.rs", RUST_ORIGINAL),
                ("c.ts", &same_file)
            ]),
            [
                vec!["a.rs:1-13", "b.rs:1-13"],
                vec!["c.ts:1-13", "c.ts:14-26", "c.ts:27-39"]
            ]
        );
    }

    fn differences_in(files: &[(&str, &str)]) -> Vec<Vec<String>> {
        let files = files
            .iter()
            .map(|(path, source)| (PathBuf::from(path), source.as_bytes().to_vec()));
        let groups = group(files);
        assert_eq!(groups.len(), 1);
        groups[0].differences.clone()
    }

    #[test]
    fn differences_show_each_renaming_once() {
        let renamed = ELIXIR_ORIGINAL
            .replace(" sum", " total")
            .replace("Logger.info", "Logger.debug");
        assert_eq!(
            differences_in(&[("a.ex", ELIXIR_ORIGINAL), ("b.ex", &renamed)]),
            [["sum", "total"], ["Logger.info", "Logger.debug"]]
        );
    }

    #[test]
    fn identical_copies_have_no_differences() {
        assert!(differences_in(&[("a.ex", ELIXIR_ORIGINAL), ("b.ex", ELIXIR_ORIGINAL)]).is_empty());
        assert_eq!(describe_differences(&[]), "identical");
    }

    #[test]
    fn described_differences_are_capped() {
        let differences: Vec<Vec<String>> = (0..6)
            .map(|i| vec![format!("a{i}"), format!("b{i}")])
            .collect();
        assert_eq!(
            describe_differences(&differences),
            "differs in: a0 / b0, a1 / b1, a2 / b2, +3 more"
        );
    }

    /// A case's name and its files.
    type Case = (String, Vec<(PathBuf, Vec<u8>)>);

    /// The folders in `dir`, each holding one case's files, by name.
    fn cases(dir: &str) -> Vec<Case> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
        let skipped = files::ignored(&dir, files::Check::Dupes).unwrap();
        let mut cases: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| {
                let case = entry.unwrap().path();
                let files = fs::read_dir(&case)
                    .unwrap()
                    .map(|file| {
                        let path = file.unwrap().path();
                        let source = fs::read(&path).unwrap();
                        (path.strip_prefix(&dir).unwrap().to_path_buf(), source)
                    })
                    // Each folder of cases has no config, so it skips what a
                    // repo skips by default, like tests.
                    .filter(|(path, _)| !skipped.matched(path, false).is_ignore())
                    .collect();
                (
                    case.file_name().unwrap().to_string_lossy().into_owned(),
                    files,
                )
            })
            .collect();
        cases.sort();
        cases
    }

    /// How many of a case's files the group reaching the most of them has a
    /// copy in.
    fn most_files_in_a_group(files: &[(PathBuf, Vec<u8>)]) -> usize {
        group(files.iter().cloned())
            .iter()
            .map(|group| {
                files
                    .iter()
                    .filter(|(path, _)| group.copies.iter().any(|copy| &copy.path == path))
                    .count()
            })
            .max()
            .unwrap_or(0)
    }

    // Every failing case is listed rather than stopping at the first, so
    // tuning shows the whole effect of a change.
    #[test]
    fn wanted_duplicates_are_found() {
        let missed: Vec<String> = cases("tests/dupes/wanted")
            .into_iter()
            .filter(|(_, files)| most_files_in_a_group(files) < files.len())
            .map(|(name, _)| name)
            .collect();
        assert!(missed.is_empty(), "missed wanted duplicates: {missed:?}");
    }

    #[test]
    fn unwanted_duplicates_are_not_found() {
        let found: Vec<String> = cases("tests/dupes/unwanted")
            .into_iter()
            .filter(|(_, files)| most_files_in_a_group(files) > 1)
            .map(|(name, _)| name)
            .collect();
        assert!(found.is_empty(), "found unwanted duplicates: {found:?}");
    }

    #[test]
    fn only_statements_are_sql() {
        assert!(is_sql("\"SELECT * FROM agents\""));
        assert!(is_sql("`delete from pairing where id = ${id}`"));
        assert!(!is_sql("\"Update branch\""));
        assert!(!is_sql("on_delete:"));
        assert!(!is_sql(":delete_all"));
    }

    #[test]
    fn clauses_passed_to_a_query_builder_are_sql() {
        assert!(is_sql("\"WHERE a.id = ?\""));
        assert!(is_sql("\"ORDER BY a.triage_id DESC, a.id\""));
        assert!(!is_sql("\"Where should this go?\""));
        assert!(!is_sql("\"JOINED\""));
    }

    #[test]
    fn languages_without_a_grammar_are_skipped() {
        let css = ".a { color: red; }\n".repeat(30);
        assert!(find_in(&[("a.css", &css), ("b.css", &css)]).is_empty());
    }

    // Tests are often written out in full on purpose, so copies in them aren't
    // worth reporting.
    #[test]
    fn rust_test_items_are_skipped() {
        for marked in [
            format!("#[cfg(test)]\nmod tests {{\n{RUST_ORIGINAL}}}\n"),
            format!("#[test]\n{RUST_ORIGINAL}"),
            format!("#[cfg(test)]\n{RUST_ORIGINAL}"),
        ] {
            assert!(
                find_in(&[("src/a.rs", &marked), ("src/b.rs", &marked)]).is_empty(),
                "{marked}"
            );
        }
    }

    #[test]
    fn code_beside_rust_tests_is_still_compared() {
        let with_tests = |test: &str| {
            format!("{RUST_ORIGINAL}\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn {test}() {{}}\n}}\n")
        };
        assert_eq!(
            find_in(&[
                ("src/a.rs", &with_tests("adds")),
                ("src/b.rs", &with_tests("weighs"))
            ])
            .len(),
            1
        );
    }
}
