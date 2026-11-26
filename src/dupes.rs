use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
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

#[derive(Clone)]
pub struct Location {
    pub path: PathBuf,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    bytes: Range<usize>,
}

#[derive(Clone)]
pub struct Group {
    pub copies: Vec<Location>,
    /// The same for every copy, wherever and whenever it appears, so groups can
    /// be matched between commits.
    pub fingerprint: u64,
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
}

/// Groups of structurally identical code in the working tree, most duplicated
/// lines first.
pub fn find(root: &Path) -> Vec<Group> {
    group(files::walk(root).filter_map(|path| {
        let source = fs::read(root.join(&path)).ok()?;
        Some((path, source))
    }))
}

/// How many times each structure appears, including single copies and copies
/// nested inside bigger ones, so a group can be compared with how much of it
/// already existed even where it wasn't reported as its own group.
pub fn copies_by_fingerprint(
    files: impl Iterator<Item = (PathBuf, Vec<u8>)>,
) -> HashMap<u64, usize> {
    fingerprint(files)
        .into_iter()
        .map(|(hash, group)| (hash, group.copies.len()))
        .collect()
}

fn group(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> Vec<Group> {
    let found = fingerprint(files);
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
    }
    // Ties are broken by location so the order is deterministic.
    groups.sort_by(|a, b| {
        b.duplicated_lines()
            .cmp(&a.duplicated_lines())
            .then_with(|| a.copies[0].path.cmp(&b.copies[0].path))
            .then(a.copies[0].lines.start().cmp(b.copies[0].lines.start()))
    });
    groups
}

fn fingerprint(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> HashMap<u64, Group> {
    let mut found: HashMap<u64, Group> = HashMap::new();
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
        };
        fingerprinter.visit(tree.root_node());
    }
    found
}

struct Fingerprinter<'a> {
    lang: &'a dyn Language,
    source: &'a [u8],
    path: &'a Path,
    found: &'a mut HashMap<u64, Group>,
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
    functions: usize,
    /// Functions whose body is only values, like `fn name() -> &str { "CSS" }`.
    value_functions: usize,
    /// The text of a match arm's pattern, for the match to compare.
    pattern: Option<u64>,
}

impl Fingerprinter<'_> {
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
            functions: 0,
            value_functions: 0,
            pattern: None,
        };

        if self.lang.identifiers().contains(&kind) {
            if self.lang.keywords().contains(&text) {
                text.hash(&mut hasher);
            }
            return leaf(hasher.clone(), hasher, 0);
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
        let mut functions = 0;
        let mut value_functions = 0;
        let mut pattern_text = None;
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
        let mut cursor = node.walk();
        // Comments are extras, and skipping them means a copy with its
        // comments edited still matches.
        for child in node.children(&mut cursor).filter(|c| !c.is_extra()) {
            let shape = self.visit(child);
            shape.hash.hash(&mut hasher);
            shape.with_values.hash(&mut with_values);
            tokens += shape.tokens;
            nodes += shape.nodes;
            bytes += shape.bytes;
            literal_bytes += shape.literal_bytes;
            passes_sql |= shape.sql;
            calls_sql |= shape.passes_sql;
            values_only &= shape.values_only;
            functions += shape.functions;
            value_functions += shape.value_functions;
            // Matching another enum's variants dispatches on something else,
            // so two lookup tables of the same shape aren't copies. The match
            // compares its arms' patterns rather than each arm, so arms with
            // the same body in one match are still copies of each other.
            if let Some(words) = shape.pattern {
                words.hash(&mut hasher);
                words.hash(&mut with_values);
            }
            if pattern.is_some_and(|pattern| pattern.id() == child.id()) {
                let mut words = DefaultHasher::new();
                child
                    .utf8_text(self.source)
                    .unwrap_or_default()
                    .split_whitespace()
                    .for_each(|word| word.hash(&mut words));
                pattern_text = Some(words.finish());
            }
            if body.is_some_and(|body| body.id() == child.id()) {
                functions += 1;
                if shape.values_only && shape.literal_bytes > 0 {
                    value_functions += 1;
                }
            }
            if self.lang.identifiers().contains(&child.kind()) {
                names.push(child.utf8_text(self.source).unwrap_or_default());
            }
        }
        // A query builder like `select_orders!("WHERE o.id = ?")` picks the
        // table by its name, so the same clause on another table is another
        // query.
        if calls_sql {
            names.hash(&mut hasher);
            names.hash(&mut with_values);
        }
        let structure = hasher.finish();
        let with_values = with_values.finish();
        // Mostly values means data, and data with different values isn't a copy.
        // So do functions that only return values, like a trait implemented
        // as a name and a list, however much of the code their signatures are.
        let only_value_functions = functions > 0 && functions == value_functions;
        let hash = if only_value_functions
            || literal_bytes * 100 >= bytes * config::DUPES_LITERAL_PERCENT
        {
            with_values
        } else {
            structure
        };

        if tokens >= MIN_TOKENS {
            let group = self.found.entry(hash).or_insert_with(|| Group {
                copies: Vec::new(),
                fingerprint: hash,
                nodes,
            });
            let end = node.end_position();
            // A node ending at column 0 ends with a newline, such as a whole
            // file, so its last line is the one before.
            let last_line = if end.column == 0 {
                end.row
            } else {
                end.row + 1
            };
            group.copies.push(Location {
                path: self.path.to_path_buf(),
                lines: node.start_position().row + 1..=last_line,
                bytes: node.byte_range(),
            });
        }
        Shape {
            hash: structure,
            with_values,
            tokens,
            nodes,
            bytes,
            literal_bytes,
            sql: false,
            passes_sql,
            values_only,
            functions,
            value_functions,
            pattern: pattern_text,
        }
    }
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

    #[test]
    fn rust() {
        check(
            "rs",
            r#"fn total(items: &[Item]) -> u32 {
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
"#,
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

    #[test]
    fn javascript() {
        check(
            "js",
            r#"export function total(items) {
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
"#,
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

    /// A case's name and its files.
    type Case = (String, Vec<(PathBuf, Vec<u8>)>);

    /// The folders in `dir`, each holding one case's files, by name.
    fn cases(dir: &str) -> Vec<Case> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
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
}
