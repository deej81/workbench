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
        [
            ("README.md".into(), "src/billing.rs".into(), 5, 100),
            ("README.md".into(), "src/invoice.rs".into(), 5, 100),
        ]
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
