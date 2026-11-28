use super::*;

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
    let groups = group(files).groups;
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
