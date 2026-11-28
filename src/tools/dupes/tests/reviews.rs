use super::*;
use crate::tools::reviewed::{Field, Review};
use crate::tools::Findings;

fn reviews_in(files: &[(&str, &str)]) -> Vec<Review> {
    let files = files
        .iter()
        .map(|(path, source)| (PathBuf::from(path), source.as_bytes().to_vec()));
    let found = group(files);
    found.reviews().cloned().collect()
}

fn copies(review: &Review) -> &Field {
    &review.key["copies"]
}

#[test]
fn copies_are_placed_by_their_file_and_what_they_are_in() {
    let method = format!(
        "impl Cart {{\n{}}}\n",
        RUST_ORIGINAL.replace("fn total", "    fn total")
    );
    let reviews = reviews_in(&[("a.rs", &method), ("b.rs", RUST_ORIGINAL)]);
    assert_eq!(
        copies(&reviews[0]),
        &Field::Many(vec!["a.rs: Cart.total".into(), "b.rs: total".into()])
    );
}

// A review is of the code, so moving it within its file, reindenting it or
// rewording its comments doesn't undo it.
#[test]
fn moving_or_commenting_a_copy_keeps_its_review() {
    let before = reviews_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", RUST_ORIGINAL)]);
    let moved = format!(
        "fn other() {{}}\n\n{}",
        RUST_ORIGINAL.replace("    let mut sum", "    // Why.\n    let mut sum")
    );
    let after = reviews_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", &moved)]);
    assert_eq!(copies(&after[0]), copies(&before[0]));
    assert_eq!(after[0].state, before[0].state);
}

#[test]
fn changing_a_copy_changes_its_state_not_its_key() {
    let before = reviews_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", RUST_ORIGINAL)]);
    let changed = RUST_ORIGINAL.replace("sum -= 10", "sum -= 20");
    let after = reviews_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", &changed)]);
    assert_eq!(copies(&after[0]), copies(&before[0]));
    assert_ne!(after[0].state, before[0].state);
}

#[test]
fn a_new_copy_is_a_different_finding() {
    let two = reviews_in(&[("a.rs", RUST_ORIGINAL), ("b.rs", RUST_ORIGINAL)]);
    let three = reviews_in(&[
        ("a.rs", RUST_ORIGINAL),
        ("b.rs", RUST_ORIGINAL),
        ("c.rs", RUST_ORIGINAL),
    ]);
    assert_ne!(two[0].id(), three[0].id());
}

// Clauses aren't in anything named, so they take the first one's name.
#[test]
fn a_run_of_clauses_is_placed_by_the_first() {
    let clauses = "\
defmodule A do
  def size(nil), do: 0
  def size([]), do: 0
  def size(list) when is_list(list) do
    list
    |> Enum.map(fn item -> item.weight * item.count end)
    |> Enum.filter(fn weight -> weight > 0 end)
    |> Enum.sum()
  end
end
";
    let reviews = reviews_in(&[
        ("a.ex", clauses),
        ("b.ex", &clauses.replace("size", "mass")),
    ]);
    assert_eq!(
        copies(&reviews[0]),
        &Field::Many(vec!["a.ex: size".into(), "b.ex: mass".into()])
    );
}
