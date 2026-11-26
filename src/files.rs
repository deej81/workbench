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
    for pattern in IGNORED {
        overrides
            .add(&format!("!{pattern}"))
            .expect("ignore patterns are valid globs");
    }
    overrides.build().expect("ignore patterns are valid globs")
}

pub fn file_lengths(root: &Path) -> Vec<(PathBuf, usize)> {
    WalkBuilder::new(root)
        .overrides(ignored(root))
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|entry| {
            let lines = line_count(&fs::read(entry.path()).ok()?)?;
            let path = entry.path().strip_prefix(root).ok()?.to_path_buf();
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
