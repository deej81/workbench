use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::SHOWN_COPIES;
use crate::measures::built_in::{self, Measures};
use crate::measures::history::Version;
use crate::tools::dupes::Group;

/// Measures of files with duplicate copies that aren't in HEAD yet.
pub(super) fn uncommitted(
    root: &Path,
    groups: &[Group],
    versions: &HashMap<PathBuf, Vec<Version>>,
) -> HashMap<PathBuf, Measures> {
    groups
        .iter()
        .flat_map(|g| &g.copies)
        .filter(|copy| {
            versions
                .get(&copy.path)
                .and_then(|v| v.last())
                .is_none_or(|v| v.measures.is_none())
        })
        .filter_map(|copy| {
            let measures = built_in::measure(&copy.path, &fs::read(root.join(&copy.path)).ok()?)?;
            Some((copy.path.clone(), measures))
        })
        .collect()
}

/// The code of the first few copies in each group, by fingerprint.
pub(super) fn snippets(root: &Path, groups: &[Group]) -> HashMap<u64, Vec<String>> {
    let mut sources: HashMap<&Path, String> = HashMap::new();
    groups
        .iter()
        .map(|group| {
            let code = group
                .copies
                .iter()
                .take(SHOWN_COPIES)
                .map(|copy| {
                    let source = sources.entry(&copy.path).or_insert_with(|| {
                        fs::read_to_string(root.join(&copy.path)).unwrap_or_default()
                    });
                    let lines: Vec<&str> = source
                        .lines()
                        .skip(copy.lines.start() - 1)
                        .take(copy.lines.end() - copy.lines.start() + 1)
                        .collect();
                    dedent(&lines)
                })
                .collect();
            (group.fingerprint, code)
        })
        .collect()
}

// Copies nested in a function would otherwise start far to the right.
fn dedent(lines: &[&str]) -> String {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}
