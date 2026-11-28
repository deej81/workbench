use super::*;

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
