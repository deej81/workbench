use super::*;

/// Each name reported, with its copies' paths by version.
fn namesakes_in(files: &[(&str, &str)]) -> Vec<(String, Vec<Vec<String>>)> {
    let files = files
        .iter()
        .map(|(path, source)| (PathBuf::from(path), source.as_bytes().to_vec()));
    group(files)
        .namesakes
        .into_iter()
        .map(|namesakes| {
            let versions = namesakes
                .versions
                .iter()
                .map(|copies| {
                    copies
                        .iter()
                        .map(|c| c.path.display().to_string())
                        .collect()
                })
                .collect();
            (namesakes.name, versions)
        })
        .collect()
}

fn elixir_module(name: &str, body: &str) -> String {
    format!("defmodule {name} do\n  def run(scope), do: require_admin(scope)\n\n{body}end\n")
}

const ADMIN_ONLY: &str = "  defp require_admin(scope) do\n    if Scope.admin?(scope), do: :ok, else: {:error, :unauthorized}\n  end\n";
const ADMIN_OR_SYSTEM: &str = "  defp require_admin(scope) do\n    if Scope.admin?(scope) or Scope.system?(scope), do: :ok, else: {:error, :unauthorized}\n  end\n";

// Too short to be duplicated code, but one name meaning two things.
#[test]
fn short_namesakes_that_drifted_are_reported_by_version() {
    let found = namesakes_in(&[
        ("a.ex", &elixir_module("A", ADMIN_ONLY)),
        ("b.ex", &elixir_module("B", ADMIN_OR_SYSTEM)),
        ("c.ex", &elixir_module("C", ADMIN_ONLY)),
    ]);
    assert_eq!(
        found,
        [(
            "require_admin".to_string(),
            vec![
                vec!["a.ex".to_string(), "c.ex".to_string()],
                vec!["b.ex".to_string()]
            ]
        )]
    );
}

#[test]
fn unrelated_helpers_sharing_a_name_are_not_namesakes() {
    let decode_json = "  defp decode(body) do\n    Jason.decode!(body)\n  end\n";
    let decode_cookie = "  defp decode({:ok, binary}, serializer) do\n    case serializer.decode(binary) do\n      {:ok, term} -> {:custom, term}\n      _ -> {:custom, %{}}\n    end\n  end\n";
    assert!(namesakes_in(&[
        ("a.ex", &elixir_module("A", decode_json)),
        ("b.ex", &elixir_module("B", decode_cookie)),
    ])
    .is_empty());
}

// Big identical copies are already a group of duplicated code.
#[test]
fn namesakes_found_as_duplicated_code_are_left_out() {
    let short = "fn half(x: u32) -> u32 {\n    x / 2\n}\n";
    assert_eq!(namesakes_in(&[("a.rs", short), ("b.rs", short)]).len(), 1);
    assert!(namesakes_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", RUST_ORIGINAL)]).is_empty());
}

#[test]
fn methods_and_public_functions_are_not_namesakes() {
    let method = "impl A {\n    fn half(x: u32) -> u32 {\n        x / 2\n    }\n}\n";
    let public = "pub fn half(x: u32) -> u32 {\n    x / 2\n}\n";
    assert!(namesakes_in(&[("a.rs", method), ("b.rs", method)]).is_empty());
    assert!(namesakes_in(&[("a.rs", public), ("b.rs", public)]).is_empty());
}

#[test]
fn namesakes_where_no_two_of_several_match_are_variants() {
    let version = |n: u32| {
        format!(
            "fn scale(x: u32) -> u32 {{\n    {}\n}}\n",
            "x * 2 + ".repeat(n as usize) + "1"
        )
    };
    let (a, b, c) = (version(1), version(2), version(3));
    assert_eq!(namesakes_in(&[("a.rs", &a), ("b.rs", &b)]).len(), 1);
    assert!(namesakes_in(&[("a.rs", &a), ("b.rs", &b), ("c.rs", &c)]).is_empty());
}
