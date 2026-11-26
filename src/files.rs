use std::fs;
use std::path::{Path, PathBuf};

use ignore::overrides::{Override, OverrideBuilder};
use ignore::WalkBuilder;

// Files nobody writes by hand. They're often huge and drown out the code people do write.
// Directory patterns use `/**` because history matching checks each file path on its own.
const IGNORED: &[&str] = &[
    // Lockfiles
    "*.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    // Vendored and minified code
    "**/vendor/**",
    "*.min.js",
    "*.min.css",
    "*.map",
    // Data and design assets
    "*.csv",
    "*.svg",
];

pub fn ignored(root: &Path) -> Override {
    let mut overrides = OverrideBuilder::new(root);
    // A repo's own list, for files only workbench should skip. A `.ignore` file
    // would hide them from ripgrep too.
    let repo = fs::read_to_string(root.join(".workbench/ignore")).unwrap_or_default();
    let repo = repo
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    for pattern in IGNORED.iter().copied().chain(repo) {
        overrides
            .add(&format!("!{pattern}"))
            .expect("ignore patterns are valid globs");
    }
    overrides.build().expect("ignore patterns are valid globs")
}

/// Paths, relative to `root`, of the working tree files worth analysing.
pub fn walk(root: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    WalkBuilder::new(root)
        .overrides(ignored(root))
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(move |entry| Some(entry.path().strip_prefix(root).ok()?.to_path_buf()))
}

pub fn file_lengths(root: &Path) -> Vec<(PathBuf, usize)> {
    walk(root)
        .filter_map(|path| {
            let lines = line_count(&fs::read(root.join(&path)).ok()?)?;
            Some((path, lines))
        })
        .collect()
}

pub fn line_count(bytes: &[u8]) -> Option<usize> {
    // Binary files have no meaningful line count and would skew the stats.
    if bytes.contains(&0) {
        return None;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    let unterminated_last_line = bytes.last().is_some_and(|&b| b != b'\n');
    Some(newlines + usize::from(unterminated_last_line))
}

pub fn sort_longest_first(files: &mut [(PathBuf, usize)]) {
    // Ties are broken by path because walk order varies between filesystems.
    files.sort_by(|(a_path, a_len), (b_path, b_len)| b_len.cmp(a_len).then(a_path.cmp(b_path)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_patterns_in_the_repos_ignore_file() {
        let dir = std::env::temp_dir().join(format!("workbench-ignore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        fs::create_dir_all(dir.join("cases")).unwrap();
        fs::write(dir.join(".workbench/ignore"), "# why\n\ncases/**\n").unwrap();
        fs::write(dir.join("a.rs"), "").unwrap();
        fs::write(dir.join("cases/b.rs"), "").unwrap();

        let paths: Vec<PathBuf> = walk(&dir).collect();
        let ignored_in_history = ignored(&dir).matched("cases/b.rs", false).is_ignore();
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(paths, [PathBuf::from("a.rs")]);
        assert!(ignored_in_history);
    }
}
