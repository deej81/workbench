use std::hash::{DefaultHasher, Hash, Hasher};

use tree_sitter::Node;

use super::shape::Shape;
use super::{worth_reporting, Fingerprinter, FILTER_MIN_TOKENS, MIN_TOKENS};

/// Clauses in a row of one function, compared as a whole because each is
/// often too small to report alone.
pub(super) struct Clauses<'t> {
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
    /// Adds `clause` to the run of clauses it continues, or starts a new run,
    /// recording the run it ends. Returns the values the clause's head
    /// dispatches on, for the code around it to compare.
    pub(super) fn add_clause<'t>(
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

    pub(super) fn record_clauses(&mut self, run: Clauses) {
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
    pub(super) fn record_filters(&mut self, filters: &[(Node, Shape)]) {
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
}
