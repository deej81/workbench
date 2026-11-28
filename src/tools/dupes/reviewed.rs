//! What a review of duplicated code is about, and what lapses it.

use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use tree_sitter::Node;

use super::{Found, Group, Leaves, Location, Namesakes, PartialFix};
use crate::language::{self, Language};
use crate::tools::embeddings;
use crate::tools::reviewed::{Field, Review};
use crate::tools::Findings;

const TOOL: &str = "dupes";

/// Each copy's place, as its file and the names of what it's in, so
/// moving it within the file keeps it, and its code without comments or
/// layout, as what the reviewer read.
type Seen = HashMap<(PathBuf, Range<usize>), (String, String)>;

impl Findings for Found {
    const NAME: &'static str = TOOL;

    fn find(root: &Path) -> io::Result<Self> {
        super::find(root)
    }

    fn reviews(&self) -> impl Iterator<Item = &Review> {
        self.groups
            .iter()
            .map(|group| &group.review)
            .chain(self.namesakes.iter().map(|namesake| &namesake.review))
    }

    /// A fix that changed some copies and not the others brings a reviewed
    /// finding back, as it shows they needed to stay in step after all.
    fn retain(&mut self, mut keep: impl FnMut(&mut Review, Option<&str>) -> bool) {
        let back = |partial_fixes: &[PartialFix]| {
            (!partial_fixes.is_empty()).then_some("but a fix missed copies")
        };
        self.groups
            .retain_mut(|group| keep(&mut group.review, back(&group.partial_fixes)));
        self.namesakes
            .retain_mut(|namesake| keep(&mut namesake.review, back(&namesake.partial_fixes)));
    }

    fn read_back(&mut self, root: &Path, reviewed: impl Fn(&Review) -> bool) -> io::Result<()> {
        self.read_history(root, reviewed)
    }
}

/// A group is about its copies' places, and a namesake about its name and
/// files. Either lapses when a copy's code changes or a copy is added.
pub(super) fn add_reviews(
    groups: &mut [Group],
    namesakes: &mut [Namesakes],
    leaves: &HashMap<PathBuf, Leaves>,
) {
    let copies = groups
        .iter()
        .flat_map(|group| &group.copies)
        .chain(namesakes.iter().flat_map(|n| n.versions.iter().flatten()));
    let seen = seen(copies, leaves);
    for group in groups {
        let copies = in_order(&group.copies, &seen);
        let places = copies.iter().map(|(place, _)| place.clone()).collect();
        group.review = Review::new(TOOL, vec![("copies", Field::Many(places))], &code(&copies));
    }
    for namesake in namesakes {
        let copies: Vec<Location> = namesake.versions.concat();
        let copies = in_order(&copies, &seen);
        let mut files: Vec<String> = namesake
            .versions
            .iter()
            .flatten()
            .map(|copy| copy.path.display().to_string())
            .collect();
        files.sort();
        let key = vec![
            ("name", Field::One(namesake.name.clone())),
            ("files", Field::Many(files)),
        ];
        namesake.review = Review::new(TOOL, key, &code(&copies));
    }
}

fn in_order<'a>(copies: &[Location], seen: &'a Seen) -> Vec<&'a (String, String)> {
    let mut copies: Vec<&(String, String)> = copies
        .iter()
        .filter_map(|copy| seen.get(&(copy.path.clone(), copy.bytes.clone())))
        .collect();
    copies.sort();
    copies
}

fn code(copies: &[&(String, String)]) -> String {
    let code: Vec<&str> = copies.iter().map(|(_, code)| code.as_str()).collect();
    code.join("\n")
}

fn seen<'a>(copies: impl Iterator<Item = &'a Location>, leaves: &HashMap<PathBuf, Leaves>) -> Seen {
    let mut by_path: HashMap<&Path, Vec<&Location>> = HashMap::new();
    for copy in copies {
        by_path.entry(&copy.path).or_default().push(copy);
    }
    let mut seen = HashMap::new();
    for (path, copies) in by_path {
        let source = &leaves[path].source;
        let Some((lang, tree)) = language::parse(path, source) else {
            continue;
        };
        let comments = embeddings::comments(&tree);
        for copy in copies {
            let place = place(path, lang, tree.root_node(), source, &copy.bytes);
            let code = without_comments(source, &copy.bytes, &comments);
            seen.insert((copy.path.clone(), copy.bytes.clone()), (place, code));
        }
    }
    seen
}

/// The copy's file and the names of what it's in, outermost first, like a
/// method's type and the method, so moving it within the file keeps its
/// place. A copy in nothing named, like a run of clauses, is placed by the
/// first thing defined in it.
fn place(
    path: &Path,
    lang: &dyn Language,
    root: Node,
    source: &[u8],
    bytes: &Range<usize>,
) -> String {
    let mut names: Vec<&str> = Vec::new();
    let mut node = root.descendant_for_byte_range(bytes.start, bytes.end);
    while let Some(around) = node {
        // A function named for what it's assigned to would be named twice.
        if let Some(name) = lang
            .item_name(around, source)
            .filter(|n| names.last() != Some(n))
        {
            names.push(name);
        }
        node = around.parent();
    }
    if names.is_empty() {
        names.extend(first_named(lang, root, source, bytes));
    }
    names.reverse();
    if names.is_empty() {
        path.display().to_string()
    } else {
        format!("{}: {}", path.display(), names.join("."))
    }
}

/// The name of the first thing defined in the copy, in the order it's read.
fn first_named<'t>(
    lang: &dyn Language,
    root: Node<'t>,
    source: &'t [u8],
    bytes: &Range<usize>,
) -> Option<&'t str> {
    let mut cursor = root
        .descendant_for_byte_range(bytes.start, bytes.end)?
        .walk();
    // Iterative, because recursing would overflow the stack on deeply nested code.
    loop {
        let node = cursor.node();
        if node.start_byte() >= bytes.start && node.end_byte() <= bytes.end {
            if let Some(name) = lang.item_name(node, source) {
                return Some(name);
            }
        }
        let overlaps = node.start_byte() < bytes.end && bytes.start < node.end_byte();
        if overlaps && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return None;
            }
        }
    }
}

/// Its words, so reindenting it, as when it moves into a block, isn't a change.
fn without_comments(source: &[u8], bytes: &Range<usize>, comments: &[Range<usize>]) -> String {
    let mut kept = Vec::new();
    let mut at = bytes.start;
    for comment in comments
        .iter()
        .filter(|c| c.start >= bytes.start && c.end <= bytes.end)
    {
        kept.extend_from_slice(&source[at..comment.start]);
        kept.push(b' ');
        at = comment.end;
    }
    kept.extend_from_slice(&source[at..bytes.end]);
    String::from_utf8_lossy(&kept)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
