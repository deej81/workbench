use super::*;

fn commit(files: &[&str]) -> BTreeSet<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

fn found(commits: &[BTreeSet<PathBuf>]) -> Vec<(String, String, usize, usize)> {
    pairs(commits)
        .iter()
        .map(|pair| {
            let [a, b] = &pair.paths;
            let (a, b) = (a.display().to_string(), b.display().to_string());
            (a, b, pair.shared, pair.percent())
        })
        .collect()
}

#[test]
fn coupling_is_shared_commits_of_the_less_changed_file() {
    let mut commits = vec![commit(&["src/billing.rs", "web/invoice.ts"]); 6];
    commits.extend(vec![commit(&["src/billing.rs"]); 4]);
    commits.extend(vec![commit(&["web/invoice.ts"]); 2]);
    assert_eq!(
        found(&commits),
        [("src/billing.rs".into(), "web/invoice.ts".into(), 6, 75)]
    );
    let pair = &pairs(&commits)[0];
    assert_eq!(pair.changes, [10, 8]);
}

#[test]
fn too_few_shared_commits_or_too_little_coupling_is_left_out() {
    let mut commits = vec![commit(&["src/billing.rs", "web/invoice.ts"]); MIN_SHARED_COMMITS - 1];
    assert_eq!(found(&commits), []);

    commits.push(commit(&["src/billing.rs", "web/invoice.ts"]));
    commits.extend(vec![commit(&["web/invoice.ts"]); 6]);
    commits.extend(vec![commit(&["src/billing.rs"]); 6]);
    assert_eq!(found(&commits), []);
    commits.pop();
    assert_eq!(found(&commits).len(), 1);
}

#[test]
fn files_in_one_directory_are_left_out() {
    let commits = vec![commit(&["src/billing.rs", "src/invoice.rs", "README.md"]); 5];
    assert_eq!(
        found(&commits),
        [("README.md".into(), "src/".into(), 5, 100)]
    );
}

#[test]
fn a_file_and_the_directory_named_after_it_are_one_place() {
    let commits = vec![commit(&["src/check.rs", "src/check/diff/git.rs", "src/checker.rs"]); 5];
    assert_eq!(
        found(&commits),
        [(
            "src/check/diff/git.rs".into(),
            "src/checker.rs".into(),
            5,
            100
        )]
    );
}

#[test]
fn commits_changing_many_files_are_skipped() {
    let sweep: Vec<String> = (0..MAX_FILES_PER_COMMIT)
        .map(|i| format!("src/{i}.rs"))
        .chain(["web/invoice.ts".to_string()])
        .collect();
    let sweep: Vec<&str> = sweep.iter().map(String::as_str).collect();
    let mut commits = vec![commit(&sweep); 5];
    assert_eq!(found(&commits), []);

    commits.extend(vec![commit(&["src/0.rs", "web/invoice.ts"]); 5]);
    assert_eq!(
        found(&commits),
        [("src/0.rs".into(), "web/invoice.ts".into(), 5, 100)]
    );
}

#[test]
fn a_review_lapses_when_coupling_moves_to_another_quarter() {
    let state = |together: usize, apart: usize| {
        let mut commits = vec![commit(&["src/billing.rs", "web/invoice.ts"]); together];
        commits.extend(vec![commit(&["src/billing.rs"]); apart]);
        commits.extend(vec![commit(&["web/invoice.ts"]); apart]);
        pairs(&commits)[0].review.state.clone()
    };
    // 100% and 90%, then 71%.
    assert_eq!(state(10, 0), state(10, 1));
    assert_ne!(state(10, 0), state(10, 4));
}

#[test]
fn files_of_one_directory_coupled_with_a_file_add_up_to_a_group() {
    let mut commits = vec![commit(&["src/files.rs", "src/language/rust.rs"]); 3];
    commits.extend(vec![commit(&["src/files.rs", "src/language/elixir.rs"]); 3]);
    commits.extend(vec![commit(&["src/files.rs"]); 2]);
    commits.extend(vec![commit(&["src/language/rust.rs"]); 2]);
    assert_eq!(
        found(&commits),
        [("src/files.rs".into(), "src/language/".into(), 6, 75)]
    );
    let group = &pairs(&commits)[0];
    assert_eq!(group.changes, [8, 8]);
    assert_eq!(
        group.siblings,
        [
            (PathBuf::from("src/language/elixir.rs"), 3),
            (PathBuf::from("src/language/rust.rs"), 3),
        ]
    );
}

#[test]
fn one_file_of_a_directory_stays_a_pair() {
    let mut commits = vec![commit(&["src/files.rs", "src/language/rust.rs"]); 5];
    commits.push(commit(&["src/files.rs", "src/language/elixir.rs"]));
    assert_eq!(
        found(&commits),
        [("src/files.rs".into(), "src/language/rust.rs".into(), 5, 100)]
    );
}

#[test]
fn a_pair_within_a_group_is_left_to_the_group() {
    let mut commits = vec![commit(&["src/files.rs", "src/language/rust.rs"]); 5];
    commits.extend(vec![commit(&["src/files.rs", "src/language/elixir.rs"]); 3]);
    assert_eq!(
        found(&commits),
        [("src/files.rs".into(), "src/language/".into(), 8, 100)]
    );
}

#[test]
fn a_group_is_reviewed_by_its_file_and_directory_until_coupling_moves() {
    let review = |rust: usize, apart: usize| {
        let mut commits = vec![commit(&["src/files.rs", "src/language/rust.rs"]); rust];
        commits.extend(vec![commit(&["src/files.rs", "src/language/elixir.rs"]); 3]);
        commits.extend(vec![commit(&["src/language/rust.rs"]); apart]);
        commits.extend(vec![commit(&["src/language/elixir.rs"]); apart]);
        commits.extend(vec![commit(&["src/files.rs"]); apart]);
        pairs(&commits).remove(0).review
    };
    assert!(review(3, 0).key.contains_key("directory"));
    assert_eq!(review(3, 0).key, review(5, 0).key);
    assert_eq!(review(3, 0).state, review(5, 0).state);
    // 100%, then 75%.
    assert_ne!(review(3, 0).state, review(3, 2).state);
}
