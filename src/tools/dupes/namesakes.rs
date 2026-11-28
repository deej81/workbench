use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use super::{describe_differences, differences, Leaves, Location, PartialFix};
use crate::config;
use crate::tools::reviewed::Review;

/// How many times each name or value appears in a definition.
type Words<'a> = HashMap<&'a [u8], usize>;

/// A module-private function, as found while fingerprinting.
pub(super) struct Definition {
    pub(super) name: String,
    pub(super) copy: Location,
    /// Its structure, as copies are matched by.
    pub(super) hash: u64,
    /// Whether it's big enough to be found as a copy.
    pub(super) reported: bool,
}

/// Private functions with the same name in several files, and code alike
/// enough to be copies of one function.
pub struct Namesakes {
    pub name: String,
    /// The copies, grouped by structure, the most copies first.
    pub versions: Vec<Vec<Location>>,
    /// Where the copies differ in names and values, when they share one
    /// structure.
    pub differences: Vec<Vec<String>>,
    /// Filled in by `Found::add_history`.
    pub partial_fixes: Vec<PartialFix>,
    pub review: Review,
}

impl Namesakes {
    pub fn copies(&self) -> usize {
        self.versions.iter().map(Vec::len).sum()
    }

    /// A line saying how the copies differ.
    pub fn describe(&self) -> String {
        match self.versions.len() {
            1 => describe_differences(&self.differences),
            versions => format!("{versions} versions, structured differently"),
        }
    }

    /// A line per copy, giving its place.
    pub fn describe_copies(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (version, copies) in self.versions.iter().enumerate() {
            // Numbered only when there's more than one, to tell them apart.
            let label = if self.versions.len() > 1 {
                format!("{} ", version + 1)
            } else {
                String::new()
            };
            for copy in copies {
                lines.push(format!(
                    "{label}{}:{}-{}",
                    copy.path.display(),
                    copy.lines.start(),
                    copy.lines.end()
                ));
            }
        }
        lines
    }
}

/// Same-named functions that have drifted into different structures first,
/// since copies that should match but don't are the likeliest bugs.
pub(super) fn namesakes(
    definitions: Vec<Definition>,
    leaves: &HashMap<PathBuf, Leaves>,
) -> Vec<Namesakes> {
    let mut by_name: BTreeMap<String, Vec<Definition>> = BTreeMap::new();
    for definition in definitions {
        by_name
            .entry(definition.name.clone())
            .or_default()
            .push(definition);
    }
    let mut found = Vec::new();
    for (name, mut definitions) in by_name {
        definitions.sort_by(|a, b| {
            a.copy
                .path
                .cmp(&b.copy.path)
                .then(a.copy.lines.start().cmp(b.copy.lines.start()))
        });
        for alike in alike(&name, definitions, leaves) {
            if let Some(namesakes) = compare(name.clone(), alike, leaves) {
                found.push(namesakes);
            }
        }
    }
    found.sort_by_key(|n| {
        (
            Reverse(n.versions.len()),
            Reverse(n.differences.len()),
            Reverse(n.copies()),
        )
    });
    found
}

/// The definitions split into groups alike enough to be copies, since
/// unrelated helpers often share a generic name like `decode`. Each joins the
/// first group whose first definition it's alike.
fn alike(
    name: &str,
    definitions: Vec<Definition>,
    leaves: &HashMap<PathBuf, Leaves>,
) -> Vec<Vec<Definition>> {
    let mut groups: Vec<(Words, Vec<Definition>)> = Vec::new();
    for definition in definitions {
        let words = words(name, &definition.copy, leaves);
        match groups
            .iter_mut()
            .find(|(first, _)| alike_words(&words, first))
        {
            Some((_, group)) => group.push(definition),
            None => groups.push((words, vec![definition])),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// `None` unless the copies are in several files and there's something the
/// duplicate groups don't already show.
fn compare(
    name: String,
    definitions: Vec<Definition>,
    leaves: &HashMap<PathBuf, Leaves>,
) -> Option<Namesakes> {
    let first = &definitions[0].copy.path;
    if definitions.iter().all(|d| d.copy.path == *first) {
        return None;
    }
    let mut versions = by_structure(&definitions);
    if versions.len() == 1 && definitions.iter().all(|d| d.reported) {
        return None;
    }
    // Where no two of several copies agree, there's no original they drifted
    // from, just variants, like a function per locale.
    if versions.len() == definitions.len() && definitions.len() > 2 {
        return None;
    }
    versions.sort_by_key(|(_, copies)| Reverse(copies.len()));
    let versions: Vec<Vec<Location>> = versions.into_iter().map(|(_, copies)| copies).collect();
    let differences = match versions.as_slice() {
        [copies] => differences(copies, leaves),
        _ => Vec::new(),
    };
    Some(Namesakes {
        name,
        versions,
        differences,
        partial_fixes: Vec::new(),
        review: Review::default(),
    })
}

/// The copies by structure, in the order each structure first appears.
fn by_structure(definitions: &[Definition]) -> Vec<(u64, Vec<Location>)> {
    let mut versions: Vec<(u64, Vec<Location>)> = Vec::new();
    for definition in definitions {
        match versions
            .iter_mut()
            .find(|(hash, _)| *hash == definition.hash)
        {
            Some((_, copies)) => copies.push(definition.copy.clone()),
            None => versions.push((definition.hash, vec![definition.copy.clone()])),
        }
    }
    versions
}

/// The names and values in `copy`, as counts, leaving out the function's own
/// name, which each clause repeats.
fn words<'a>(name: &str, copy: &Location, leaves: &'a HashMap<PathBuf, Leaves>) -> Words<'a> {
    let file = &leaves[&copy.path];
    let mut words = HashMap::new();
    for shown in &file.shown[copy.leaves.clone()] {
        let word = &file.source[shown.clone()];
        if word != name.as_bytes() {
            *words.entry(word).or_insert(0) += 1;
        }
    }
    words
}

/// Whether the share of names and values two definitions have in common is
/// at least `NAMESAKES_ALIKE_PERCENT`.
fn alike_words(a: &Words, b: &Words) -> bool {
    let total: usize = a.values().chain(b.values()).sum();
    let shared: usize = a
        .iter()
        .map(|(word, count)| (*count).min(b.get(word).copied().unwrap_or(0)))
        .sum();
    total == 0 || shared * 2 * 100 >= total * config::NAMESAKES_ALIKE_PERCENT
}
