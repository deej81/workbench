use super::sql::is_sql;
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
            let files = files_under(&case)
                .into_iter()
                .map(|path| {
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

// Recursive, because some cases need the paths a framework keeps files in.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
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
        format!(
            "{RUST_ORIGINAL}\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn {test}() {{}}\n}}\n"
        )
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
