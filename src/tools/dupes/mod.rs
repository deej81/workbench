use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use crate::files;
use crate::tools::reviewed::Review;
use fingerprint::fingerprint;

mod drift;
mod fingerprint;
mod namesakes;
mod reviewed;
mod sql;
mod values;

pub use drift::{describe_partial_fixes, PartialFix};
pub use namesakes::Namesakes;
pub use values::values;

/// What duplicate detection can't find, so a reader knows to look further.
pub const SCOPE: &str = "Only copies with the same structure, or private functions sharing a name, are found. Copies rewritten in another shape, and short expressions repeated across files, aren't.";

// Enough to judge whether copies do the same thing, without big groups costing
// many tokens.
const MAX_DIFFERENCES: usize = 3;
const MAX_NAME_CHARS: usize = 40;

#[derive(Clone)]
pub struct Location {
    pub path: PathBuf,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    bytes: Range<usize>,
    /// Indexes into its file's names and values.
    leaves: Range<usize>,
}

#[derive(Clone)]
pub struct Group {
    pub copies: Vec<Location>,
    /// The same for every copy, wherever and whenever it appears, so groups can
    /// be matched between commits.
    pub fingerprint: u64,
    /// The names and values that differ between copies, one entry per place
    /// with the distinct texts in copy order, each pairing listed once.
    pub differences: Vec<Vec<String>>,
    /// Filled in by `Found::add_history`.
    pub partial_fixes: Vec<PartialFix>,
    /// Filled in once the groups are final.
    pub review: Review,
    nodes: usize,
}

impl Group {
    // The shortest copy, so reformatting one copy doesn't inflate the count.
    pub fn lines(&self) -> usize {
        self.copies
            .iter()
            .map(|copy| copy.lines.end() - copy.lines.start() + 1)
            .min()
            .unwrap_or(0)
    }

    pub fn duplicated_lines(&self) -> usize {
        self.lines() * (self.copies.len() - 1)
    }

    fn spans_files(&self) -> bool {
        self.copies
            .iter()
            .any(|copy| copy.path != self.copies[0].path)
    }
}

/// A line saying where copies differ, since matching ignores names and values.
pub fn describe_differences(differences: &[Vec<String>]) -> String {
    if differences.is_empty() {
        return "identical".to_string();
    }
    let mut shown: Vec<String> = differences
        .iter()
        .take(MAX_DIFFERENCES)
        .map(|texts| {
            let mut text = texts[..texts.len().min(MAX_DIFFERENCES)].join(" / ");
            if texts.len() > MAX_DIFFERENCES {
                text.push_str(" / …");
            }
            text
        })
        .collect();
    if differences.len() > MAX_DIFFERENCES {
        shown.push(format!("+{} more", differences.len() - MAX_DIFFERENCES));
    }
    format!("differs in: {}", shown.join(", "))
}

/// Duplicated code in the working tree.
#[derive(Default)]
pub struct Found {
    /// Groups of structurally identical code, those spanning several files
    /// first, then those with the most duplicated lines.
    pub groups: Vec<Group>,
    pub namesakes: Vec<Namesakes>,
}

impl Found {
    /// Adds the fixes that changed some copies and not the others, and moves
    /// the groups they missed copies of first, as a fix that missed a copy may
    /// be a bug still in it.
    pub fn add_history(&mut self, root: &Path) -> io::Result<()> {
        self.read_history(root, |_| true)?;
        self.groups.sort_by_key(|g| g.partial_fixes.is_empty());
        self.namesakes.sort_by_key(|n| n.partial_fixes.is_empty());
        Ok(())
    }

    /// Fills in the partial fixes of the groups and namesakes whose review
    /// `wanted` picks. Copies that are identical now were changed alike in the
    /// end, so they're left out.
    fn read_history(&mut self, root: &Path, wanted: impl Fn(&Review) -> bool) -> io::Result<()> {
        let groups = self
            .groups
            .iter_mut()
            .filter(|g| !g.differences.is_empty() && wanted(&g.review));
        let namesakes = self
            .namesakes
            .iter_mut()
            .filter(|n| (n.versions.len() > 1 || !n.differences.is_empty()) && wanted(&n.review));
        let mut sets: Vec<(Vec<Location>, &mut Vec<PartialFix>)> = groups
            .map(|g| (g.copies.clone(), &mut g.partial_fixes))
            .chain(namesakes.map(|n| (n.versions.concat(), &mut n.partial_fixes)))
            .collect();
        // Spares check and validate a git call when nothing they found is reviewed.
        if sets.is_empty() {
            return Ok(());
        }
        let logs = drift::Logs::read(root, sets.iter().flat_map(|(copies, _)| copies))?;
        for (copies, partial_fixes) in &mut sets {
            **partial_fixes = logs.partial_fixes(copies);
        }
        Ok(())
    }
}

pub fn find(root: &Path) -> io::Result<Found> {
    Ok(group(files::walk(root, files::Check::Dupes)?.filter_map(
        |path| {
            let source = fs::read(root.join(&path)).ok()?;
            Some((path, source))
        },
    )))
}

/// How many times each structure appears, including single copies and copies
/// nested inside bigger ones, so a group can be compared with how much of it
/// already existed even where it wasn't reported as its own group.
pub fn copies_by_fingerprint(
    files: impl Iterator<Item = (PathBuf, Vec<u8>)>,
) -> HashMap<u64, usize> {
    fingerprint(files)
        .0
        .into_iter()
        .map(|(hash, group)| (hash, group.copies.len()))
        .collect()
}

fn group(files: impl Iterator<Item = (PathBuf, Vec<u8>)>) -> Found {
    let (found, leaves, definitions) = fingerprint(files);
    let mut groups: Vec<Group> = found
        .into_values()
        .filter(|group| group.copies.len() > 1)
        .collect();
    // Largest first, so enclosing copies are kept before what they enclose. A
    // group survives if any copy lies outside them, because that copy is
    // duplication the enclosing group doesn't already show.
    groups.sort_by_key(|group| Reverse(group.nodes));
    let mut kept: HashMap<PathBuf, Vec<Range<usize>>> = HashMap::new();
    groups.retain(|group| {
        let nested = group.copies.iter().all(|copy| {
            kept.get(&copy.path).is_some_and(|ranges| {
                ranges
                    .iter()
                    .any(|r| r.start <= copy.bytes.start && copy.bytes.end <= r.end)
            })
        });
        if !nested {
            for copy in &group.copies {
                kept.entry(copy.path.clone())
                    .or_default()
                    .push(copy.bytes.clone());
            }
        }
        !nested
    });

    for group in &mut groups {
        group.copies.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then(a.lines.start().cmp(b.lines.start()))
        });
        group.differences = differences(&group.copies, &leaves);
    }
    // Copies across files are what sharing code would remove, while copies in
    // one file are often kept side by side on purpose. Ties are broken by
    // location so the order is deterministic.
    groups.sort_by(|a, b| {
        b.spans_files()
            .cmp(&a.spans_files())
            .then(b.duplicated_lines().cmp(&a.duplicated_lines()))
            .then_with(|| a.copies[0].path.cmp(&b.copies[0].path))
            .then(a.copies[0].lines.start().cmp(b.copies[0].lines.start()))
    });
    let mut namesakes = namesakes::namesakes(definitions, &leaves);
    reviewed::add_reviews(&mut groups, &mut namesakes, &leaves);
    Found { groups, namesakes }
}

fn differences(copies: &[Location], leaves: &HashMap<PathBuf, Leaves>) -> Vec<Vec<String>> {
    let copies: Vec<(&[u8], &[Range<usize>])> = copies
        .iter()
        .map(|copy| {
            let file = &leaves[&copy.path];
            (file.source.as_slice(), &file.shown[copy.leaves.clone()])
        })
        .collect();
    let places = copies
        .iter()
        .map(|(_, shown)| shown.len())
        .min()
        .unwrap_or(0);
    let mut differences: Vec<Vec<String>> = Vec::new();
    for place in 0..places {
        let mut texts: Vec<String> = Vec::new();
        for (source, shown) in &copies {
            let text = shown_text(&source[shown[place].clone()]);
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        if texts.len() > 1 && !differences.contains(&texts) {
            differences.push(texts);
        }
    }
    differences
}

/// A file's names and values, in order, as the bytes shown where copies
/// differ.
struct Leaves {
    source: Vec<u8>,
    shown: Vec<Range<usize>>,
}

// Literals are compared by their words, so reformatting one doesn't show as a
// difference.
fn shown_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match text.char_indices().nth(MAX_NAME_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

#[cfg(test)]
mod tests;
