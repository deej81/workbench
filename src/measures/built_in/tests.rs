use super::*;

#[test]
fn complexity_counts_indentation_levels() {
    let two_spaces = "fn a() {\n  if b {\n    c();\n\n  }\n}\n";
    let tabs = "fn a() {\n\tif b {\n\t\tc();\n\t}\n}\n";
    // The block comment's one-space steps don't outnumber the code's.
    let commented = "/**\n * a\n */\nfn a() {\n    if b {\n        c();\n    }\n}\n";
    assert_eq!(complexity(two_spaces.as_bytes()), 4);
    assert_eq!(complexity(tabs.as_bytes()), 4);
    assert_eq!(complexity(commented.as_bytes()), 4);
    assert_eq!(complexity(b"a\nb\n"), 0);
}

fn function(path: &str, source: &str, name: &str) -> Function {
    functions(Path::new(path), source.as_bytes())
        .unwrap()
        .into_iter()
        .find(|function| function.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no function {name}"))
}

#[test]
fn longest_function_spans_its_lines() {
    let rust = "fn a() {}\n\nfn b() {\n    c();\n}\n";
    let elixir =
        "defmodule A do\n  def a(x) when x > 0 do\n    x\n  end\n\n  def a(_), do: 0\nend\n";
    let longest = |path, source: &str| {
        measure(Path::new(path), source.as_bytes()).and_then(|m| m.longest_function)
    };
    assert_eq!(longest("a.rs", rust), Some(3));
    assert_eq!(longest("a.ex", elixir), Some(3));
    assert_eq!(longest("a.md", "# fn a() {}\n"), None);
    assert_eq!(function("a.rs", rust, "b").lines, 3..=5);
}

#[test]
fn own_lines_leave_out_nested_functions() {
    let wrapper = r#"describe("a", () => {
  const setup = () => {
    return 1;
  };
  test("b", () => {
    expect(setup()).toBe(1);
    expect(setup()).toBe(1);
  });
});
"#;
    let rust = "fn outer() {\n    fn inner() {\n        a();\n    }\n    inner();\n}\n";
    let elixir = "def a(xs) do\n  Enum.map(xs, fn x ->\n    x + 1\n  end)\nend\n";
    let functions = functions(Path::new("a.test.ts"), wrapper.as_bytes()).unwrap();
    // The callback passed to `describe` has no name.
    assert_eq!(functions[0].own_lines, 4);
    assert_eq!(function("a.test.ts", wrapper, "setup").own_lines, 3);
    assert_eq!(function("a.rs", rust, "outer").own_lines, 3);
    // `Enum.map(xs, fn x ->` stays a line of `a`.
    assert_eq!(function("a.ex", elixir, "a").own_lines, 3);
}

#[test]
fn functions_mostly_of_values_are_left_out_of_the_longest() {
    let locale = r#"const error = () => {
  const Sizable = {
    string: { unit: "characters", verb: "to have" },
    file: { unit: "bytes", verb: "to have" },
    array: { unit: "items", verb: "to have" },
  };
  return (issue) => Sizable[issue.origin];
};

function check(a) {
  validate(a);
}
"#;
    let error = function("en.ts", locale, "error");
    assert!(error.mostly_values);
    assert!(!function("en.ts", locale, "check").mostly_values);
    let measures = measure(Path::new("en.ts"), locale.as_bytes()).unwrap();
    assert_eq!(measures.longest_function, Some(3));
}

#[test]
fn nesting_counts_control_flow_only() {
    let rust = r#"fn a(x: u8) -> u8 {
    if x == 0 {
        0
    } else if x == 1 {
        match x {
            _ => 1,
        }
    } else {
        2
    }
}

fn b() -> Vec<u8> {
    let p = Point {
        x: call(
            other(1),
        ),
    };
    items.iter().map(|i| {
        if i { 1 } else { 0 }
    }).collect()
}
"#;
    let tsx = r#"function BlogToc({ items }) {
  return (
    <nav>
      <ul>
        <li>
          {items.map((item) => (
            <a href={item.url}>{item.title}</a>
          ))}
        </li>
      </ul>
    </nav>
  );
}
"#;
    let elixir = r#"def a(conn) do
  doc = """
    indented
      text
  """
  opts = %{
    a: %{b: 1}
  }
  case conn do
    nil ->
      Enum.each(opts, fn x ->
        if x, do: x
      end)
  end
end
"#;
    let straight = "fn a() {\n    b();\n}\n";
    assert_eq!(function("a.rs", rust, "a").nesting, 2);
    assert_eq!(function("a.rs", rust, "b").nesting, 2);
    assert_eq!(function("a.tsx", tsx, "BlogToc").nesting, 1);
    assert_eq!(function("a.ex", elixir, "a").nesting, 3);
    assert_eq!(function("a.rs", straight, "a").nesting, 0);
    let measures = measure(Path::new("a.rs"), rust.as_bytes()).unwrap();
    assert_eq!(measures.nesting, Some(2));
}
