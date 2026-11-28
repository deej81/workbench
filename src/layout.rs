//! Sibling layouts: features built the same way, like three games, should keep
//! the same kinds of file in the same places, so knowing where a piece lives for
//! one tells you where it lives for the others.
//!
//! A feature's name shows up at the start of path components, as in
//! `live/countdown_live.ex` or `priv/countdown/`. Putting `{}` in its place
//! gives the file's role, `live/{}_live.ex`. Names sharing many roles are
//! siblings, and a role most siblings have is a gap in the ones without it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::files::{self, Check};
use crate::history::{self, Blobs};

/// Fewer shared roles than this is a coincidence of naming, like `accounts` and
/// `countdown` both having a context module and a test.
const MIN_SHARED_ROLES: usize = 4;
/// Of the roles either name has, the share both have, as a percentage. Keeps
/// out a feature that only shares the generic roles every context has.
const MIN_OVERLAP_PERCENT: usize = 40;
/// A role this many names have is just a flat directory, like `src/{}.rs`, and
/// says nothing about which of them are alike. Pairing them all would also be
/// quadratic in the directory's size.
const MAX_NAMES_PER_ROLE: usize = 40;
/// Two siblings can't outvote each other, so a gap needs a majority of three.
const MIN_SIBLINGS: usize = 3;

pub struct Group {
    /// Sorted.
    pub siblings: Vec<String>,
    pub shared_roles: usize,
    pub gaps: Vec<Gap>,
    pub scattered: Vec<Scattered>,
}

impl Group {
    pub fn has_findings(&self) -> bool {
        !self.gaps.is_empty() || !self.scattered.is_empty()
    }
}

/// One kind of file, like `components.ex`, in a different place per sibling.
pub struct Scattered {
    pub kind: String,
    /// Each role with the siblings that have it.
    pub places: Vec<(String, Vec<String>)>,
}

/// A role most siblings have and some don't.
pub struct Gap {
    pub role: String,
    pub missing: Vec<String>,
    /// A sibling's file in this role, to show what's meant.
    pub example: PathBuf,
}

pub fn find(root: &Path) -> io::Result<Vec<Group>> {
    // Binary assets, like a font's weights or an icon per theme, are alike in
    // name only.
    let paths: Vec<PathBuf> = files::walk(root, Check::Layout)?
        .filter(|path| is_text(&root.join(path)))
        .collect();
    Ok(groups(&paths))
}

/// As `find`, for the files at `commit` rather than in the working tree.
pub fn find_at(root: &Path, commit: &str) -> io::Result<Vec<Group>> {
    let mut blobs = Blobs::open(root)?;
    let mut paths = Vec::new();
    for (path, blob) in history::tree_files(root, &files::ignored(root, Check::Layout)?, commit)? {
        if is_text_start(&blobs.read(&blob)?) {
            paths.push(path);
        }
    }
    Ok(groups(&paths))
}

fn is_text(path: &Path) -> bool {
    let mut start = Vec::new();
    File::open(path)
        .and_then(|file| file.take(TEXT_TEST_BYTES).read_to_end(&mut start))
        .is_ok_and(|_| is_text_start(&start))
}

// Git's own test: a NUL in the first 8000 bytes.
const TEXT_TEST_BYTES: u64 = 8000;

fn is_text_start(bytes: &[u8]) -> bool {
    !bytes
        .iter()
        .take(TEXT_TEST_BYTES as usize)
        .any(|&byte| byte == 0)
}

pub fn groups(paths: &[PathBuf]) -> Vec<Group> {
    let roles = roles(paths);
    let overlap = overlap(&roles);
    let mut sibling_sets: Vec<Vec<String>> = clusters(&overlap)
        .into_iter()
        .filter(|set| set.len() >= MIN_SIBLINGS)
        .collect();
    // `countdown_live`, `factor_four_live`… repeat what `countdown`,
    // `factor_four`… already show, from one level down.
    let all: Vec<Vec<String>> = sibling_sets.clone();
    sibling_sets.retain(|set| !all.iter().any(|other| extends(set, other)));

    let mut groups: Vec<Group> = sibling_sets
        .into_iter()
        .filter_map(|siblings| group(siblings, &roles))
        .collect();
    groups.sort_by(|a, b| {
        b.gaps
            .len()
            .cmp(&a.gaps.len())
            .then(a.siblings.cmp(&b.siblings))
    });
    groups
}

/// Role -> name -> that name's file in the role.
fn roles(paths: &[PathBuf]) -> BTreeMap<String, BTreeMap<String, PathBuf>> {
    let mut roles: BTreeMap<String, BTreeMap<String, PathBuf>> = BTreeMap::new();
    for path in paths {
        let components = normalized(path);
        let names: BTreeSet<String> = components
            .iter()
            .flat_map(|(stem, _)| prefixes(stem))
            .collect();
        for name in names {
            roles
                .entry(role(&components, &name))
                .or_default()
                .entry(name)
                .or_insert_with(|| path.clone());
        }
    }
    roles
}

/// Percent of the roles either name has that both have, for names sharing
/// enough roles to be siblings.
fn overlap(roles: &BTreeMap<String, BTreeMap<String, PathBuf>>) -> HashMap<(&str, &str), usize> {
    let mut role_count: HashMap<&str, usize> = HashMap::new();
    let mut shared: HashMap<(&str, &str), usize> = HashMap::new();
    for names in roles.values() {
        if !(2..=MAX_NAMES_PER_ROLE).contains(&names.len()) {
            continue;
        }
        let names: Vec<&str> = names.keys().map(String::as_str).collect();
        for (i, a) in names.iter().enumerate() {
            *role_count.entry(a).or_default() += 1;
            for b in &names[i + 1..] {
                *shared.entry((a, b)).or_default() += 1;
            }
        }
    }

    let mut overlap: HashMap<(&str, &str), usize> = HashMap::new();
    for (&(a, b), &both) in &shared {
        if both >= MIN_SHARED_ROLES {
            let either = role_count[a] + role_count[b] - both;
            overlap.insert((a, b), both * 100 / either);
            overlap.insert((b, a), both * 100 / either);
        }
    }
    overlap
}

/// `None` when the siblings are only ever whole files, like `LICENSE-MIT` and
/// `UNLICENSE` side by side in each crate: alike, but with no layout of their own.
fn group(
    siblings: Vec<String>,
    roles: &BTreeMap<String, BTreeMap<String, PathBuf>>,
) -> Option<Group> {
    let mut structured = false;
    let mut shared_roles = 0;
    let mut gaps = Vec::new();
    let mut by_kind: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    for (role, names) in roles {
        let having: Vec<&String> = siblings.iter().filter(|s| names.contains_key(*s)).collect();
        if having.len() == siblings.len() {
            shared_roles += 1;
            structured |= !kind(role).is_empty();
            continue;
        }
        if !having.is_empty() {
            by_kind
                .entry(kind(role))
                .or_default()
                .push((role.clone(), having.iter().map(|s| s.to_string()).collect()));
        }
        if having.len() * 2 > siblings.len() {
            gaps.push(Gap {
                role: role.clone(),
                missing: siblings
                    .iter()
                    .filter(|s| !names.contains_key(*s))
                    .cloned()
                    .collect(),
                example: names[having[0]].clone(),
            });
        }
    }
    structured.then_some(Group {
        siblings,
        shared_roles,
        gaps,
        scattered: scattered(by_kind),
    })
}

/// Places that overlap are a sibling with two files of the kind, not one file
/// put somewhere else.
fn scattered(by_kind: BTreeMap<String, Vec<(String, Vec<String>)>>) -> Vec<Scattered> {
    by_kind
        .into_iter()
        .filter(|(kind, places)| {
            let holders: usize = places.iter().map(|(_, having)| having.len()).sum();
            let distinct: BTreeSet<&String> =
                places.iter().flat_map(|(_, having)| having).collect();
            !kind.is_empty() && places.len() > 1 && holders == distinct.len()
        })
        .map(|(kind, places)| Scattered { kind, places })
        .collect()
}

/// What a role's file is, wherever it sits: `live/{}_live/components.ex` and
/// `components/{}_components.ex` are both `components.ex`. A different
/// extension is a different layer, like a JS board drawing an Elixir one.
///
/// Empty when the file is named only for the feature, like `assets/js/{}.js`,
/// or when the feature's name is further up than the file's own directory: a
/// `util.rs` deep inside a crate is a name any module tree uses, not the
/// crate's one place for utilities.
fn kind(role: &str) -> String {
    let mut components = role.rsplit('/');
    let file = components.next().unwrap_or(role);
    let parent = components.next().unwrap_or("");
    if !file.contains("{}") && !parent.contains("{}") {
        return String::new();
    }
    let (stem, ext) = file.split_at(file.find('.').unwrap_or(file.len()));
    let stem = stem.trim_start_matches("{}").trim_start_matches('_');
    if stem.is_empty() {
        return String::new();
    }
    format!("{stem}{ext}")
}

/// Each component as snake_case words, split into stem and extension, so
/// `AreaMazeLive.tsx`, `area-maze-live.tsx` and `area_maze_live.tsx` match.
fn normalized(path: &Path) -> Vec<(String, String)> {
    path.iter()
        .map(|component| {
            let component = component.to_string_lossy();
            let (stem, ext) = match component.find('.') {
                Some(dot) if dot > 0 => component.split_at(dot),
                _ => (&*component, ""),
            };
            (snake_case(stem), ext.to_string())
        })
        .collect()
}

fn snake_case(text: &str) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in text.chars() {
        if c == '-' || c == '_' || c == ' ' {
            out.push('_');
            previous_lower = false;
            continue;
        }
        if c.is_uppercase() && previous_lower {
            out.push('_');
        }
        out.extend(c.to_lowercase());
        previous_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    out
}

/// `area_maze_live` -> `area`, `area_maze`, `area_maze_live`.
fn prefixes(stem: &str) -> Vec<String> {
    let words: Vec<&str> = stem.split('_').filter(|w| !w.is_empty()).collect();
    (1..=words.len()).map(|n| words[..n].join("_")).collect()
}

fn role(components: &[(String, String)], name: &str) -> String {
    components
        .iter()
        .map(|(stem, ext)| {
            let stem = if stem == name {
                "{}".to_string()
            } else if let Some(rest) = stem.strip_prefix(name).filter(|r| r.starts_with('_')) {
                format!("{{}}{rest}")
            } else {
                stem.clone()
            };
            format!("{stem}{ext}")
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether every name in `set` is a name in `other` with words added.
fn extends(set: &[String], other: &[String]) -> bool {
    set != other
        && set.iter().all(|name| {
            other.iter().any(|base| {
                name.strip_prefix(base.as_str())
                    .is_some_and(|r| r.starts_with('_'))
            })
        })
}

/// Average-linkage clustering: merge the two most alike clusters until no pair
/// averages `MIN_OVERLAP_PERCENT`. Merging on any one link instead would chain
/// a feature on through the one sibling it resembles, like `billing` through
/// the game that also has a context, a LiveView and a test.
fn clusters(overlap: &HashMap<(&str, &str), usize>) -> Vec<Vec<String>> {
    let names: BTreeSet<&str> = overlap.keys().map(|&(a, _)| a).collect();
    let mut clusters: Vec<Vec<&str>> = names.into_iter().map(|name| vec![name]).collect();
    while let Some((i, j)) = most_alike(overlap, &clusters) {
        let merged = clusters.swap_remove(j);
        clusters[i].extend(merged);
    }
    clusters
        .into_iter()
        .map(|cluster| {
            let mut set: Vec<String> = cluster.into_iter().map(str::to_string).collect();
            set.sort();
            set
        })
        .collect()
}

/// The two clusters with the highest average overlap, if it reaches
/// `MIN_OVERLAP_PERCENT`.
fn most_alike(
    overlap: &HashMap<(&str, &str), usize>,
    clusters: &[Vec<&str>],
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for i in 0..clusters.len() {
        for j in i + 1..clusters.len() {
            let score = average_overlap(overlap, &clusters[i], &clusters[j]);
            if score >= MIN_OVERLAP_PERCENT && best.is_none_or(|(s, _, _)| score > s) {
                best = Some((score, i, j));
            }
        }
    }
    best.map(|(_, i, j)| (i, j))
}

fn average_overlap(overlap: &HashMap<(&str, &str), usize>, a: &[&str], b: &[&str]) -> usize {
    let total: usize = a
        .iter()
        .flat_map(|x| {
            b.iter()
                .map(move |y| overlap.get(&(*x, *y)).copied().unwrap_or(0))
        })
        .sum();
    total / (a.len() * b.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each feature in a role, as TypeScript paths.
    fn tree(features: &[&str], roles: &[&str]) -> Vec<PathBuf> {
        features
            .iter()
            .flat_map(|feature| roles.iter().map(move |role| role.replace("{}", feature)))
            .map(PathBuf::from)
            .collect()
    }

    const ROLES: &[&str] = &[
        "src/features/{}/index.ts",
        "src/features/{}/api.ts",
        "src/pages/{}Page.tsx",
        "src/store/{}-slice.ts",
        "tests/{}.test.ts",
    ];

    #[test]
    fn features_laid_out_alike_have_no_findings() {
        let groups = groups(&tree(&["Orders", "Invoices", "Customers"], ROLES));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].siblings, ["customers", "invoices", "orders"]);
        assert_eq!(groups[0].shared_roles, ROLES.len());
        assert!(groups[0].gaps.is_empty());
        assert!(groups[0].scattered.is_empty());
    }

    #[test]
    fn a_role_most_siblings_have_is_a_gap() {
        let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
        paths.retain(|path| path != Path::new("src/store/Customers-slice.ts"));
        let gaps = &groups(&paths)[0].gaps;
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].role, "src/store/{}_slice.ts");
        assert_eq!(gaps[0].missing, ["customers"]);
    }

    #[test]
    fn one_kind_of_file_in_a_place_per_sibling_is_scattered() {
        let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
        paths.extend(
            [
                "src/features/orders/hooks.ts",
                "src/hooks/invoicesHooks.ts",
                "src/pages/customers/hooks.ts",
            ]
            .map(PathBuf::from),
        );
        let scattered = &groups(&paths)[0].scattered;
        assert_eq!(scattered.len(), 1);
        assert_eq!(scattered[0].kind, "hooks.ts");
        assert_eq!(scattered[0].places.len(), 3);
    }

    #[test]
    fn generic_names_deep_inside_a_feature_are_not_scattered() {
        let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
        paths.extend(
            [
                "src/features/orders/lib/util.ts",
                "src/features/invoices/util/util.ts",
            ]
            .map(PathBuf::from),
        );
        assert!(groups(&paths)[0].scattered.is_empty());
    }

    #[test]
    fn files_alike_only_as_whole_files_are_not_siblings() {
        let paths = tree(
            &["LICENSE-MIT", "UNLICENSE", "COPYING"],
            &[
                "crates/a/{}",
                "crates/b/{}",
                "crates/c/{}",
                "crates/d/{}",
                "crates/e/{}",
            ],
        );
        assert!(groups(&paths).is_empty());
    }

    #[test]
    fn a_feature_resembling_one_sibling_is_not_chained_on() {
        let mut paths = tree(&["Orders", "Invoices", "Customers"], ROLES);
        // Shares the pages, store and tests roles with every sibling, but not
        // the feature folder.
        paths.extend(tree(&["Settings"], &ROLES[2..]));
        assert_eq!(
            groups(&paths)[0].siblings,
            ["customers", "invoices", "orders"]
        );
    }

    #[test]
    fn names_one_level_down_are_not_a_second_group() {
        let paths = tree(
            &["Orders", "Invoices", "Customers"],
            &[
                "src/{}/index.ts",
                "src/{}/api.ts",
                "src/{}/{}_view/index.tsx",
                "src/{}/{}_view/list.tsx",
                "src/{}/{}_view/detail.tsx",
                "src/{}/{}_view/form.tsx",
            ],
        );
        let groups = groups(&paths);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].siblings, ["customers", "invoices", "orders"]);
    }
}
