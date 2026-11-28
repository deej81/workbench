use super::*;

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
        .groups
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
