use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::dupes::{self, Group};
use crate::files::{self, Measures};
use crate::history::{self, Commit, History, Version};
use crate::language;
use crate::stats::{self, Summary};

pub mod html;
pub mod text;

const TOP_FILES: usize = 5;
// Enough to compare by eye; groups with dozens of copies would swamp the page.
pub const SHOWN_COPIES: usize = 4;
// Measured back from the HEAD commit rather than now, so the fixture reports
// don't change as time passes.
pub const CHANGE_WINDOW_DAYS: i64 = 90;

pub struct Metric {
    pub html_label: &'static str,
    pub text_label: &'static str,
    /// `None` where the section has nothing this metric can measure.
    pub value: fn(&Summary) -> Option<f64>,
}

// One table for both outputs, so adding a metric can't leave them disagreeing.
pub const METRICS: [Metric; 8] = [
    Metric {
        html_label: "Files",
        text_label: "files",
        value: |s| Some(s.files as f64),
    },
    Metric {
        html_label: "Median file length (lines)",
        text_label: "median lines",
        value: |s| Some(s.lines.median),
    },
    Metric {
        html_label: "Mean file length (lines)",
        text_label: "mean lines",
        value: |s| Some(s.lines.mean),
    },
    Metric {
        html_label: "Longest file (lines)",
        text_label: "max lines",
        value: |s| Some(s.lines.max as f64),
    },
    Metric {
        html_label: "Longest function (lines)",
        text_label: "longest function",
        value: |s| s.longest_function.map(|l| l as f64),
    },
    Metric {
        html_label: "Median file complexity",
        text_label: "median complexity",
        value: |s| Some(s.complexity.median),
    },
    Metric {
        html_label: "Mean file complexity",
        text_label: "mean complexity",
        value: |s| Some(s.complexity.mean),
    },
    Metric {
        html_label: "Most complex file",
        text_label: "max complexity",
        value: |s| Some(s.complexity.max as f64),
    },
];

/// Everything the reports show, gathered in one pass over history so that every
/// output renders the same data.
pub struct Report {
    pub name: String,
    /// Oldest first.
    pub commits: Vec<Commit>,
    /// All files first, then each language with the most files first.
    pub sections: Vec<Section>,
    /// Every file at HEAD changed in the window, highest score first.
    pub hotspots: Vec<Hotspot>,
    pub groups: Vec<Group>,
    versions: HashMap<PathBuf, Vec<Version>>,
    /// Measures of files with duplicate copies that aren't in HEAD yet, so they
    /// can still be reported on without history.
    uncommitted: HashMap<PathBuf, Measures>,
    /// The code of the first few copies in each group, by fingerprint, so people
    /// can compare them without opening the files.
    snippets: HashMap<u64, Vec<String>>,
}

pub struct Section {
    pub name: &'static str,
    /// One per commit, `None` where the section had no files.
    pub points: Vec<Option<Summary>>,
    /// The top few of `hotspot_count`.
    pub hotspots: Vec<Hotspot>,
    pub hotspot_count: usize,
    /// The top few of `group_count`.
    pub dupes: Vec<Group>,
    pub group_count: usize,
    /// Across all `group_count` groups, not only those in `dupes`.
    pub duplicated_lines: usize,
}

#[derive(Clone)]
pub struct Hotspot {
    pub path: PathBuf,
    pub complexity: usize,
    pub changes: usize,
}

impl Hotspot {
    pub fn score(&self) -> usize {
        self.complexity * self.changes
    }
}

/// What the report knows about one file at HEAD.
pub struct FileReport<'a> {
    pub path: &'a Path,
    pub language: Option<&'static str>,
    pub measures: Measures,
    /// Commits in the window that changed it, since any rewrite.
    pub changes: usize,
    /// 1-based position in `Report::hotspots`, if it changed in the window.
    pub rank: Option<usize>,
    /// Oldest first, each holding until the next.
    pub versions: &'a [Version],
    /// Groups with a copy in this file, including the copies elsewhere.
    pub dupes: Vec<&'a Group>,
}

impl FileReport<'_> {
    pub fn score(&self) -> usize {
        self.measures.complexity * self.changes
    }

    pub fn committed(&self) -> bool {
        !self.versions.is_empty()
    }

    pub fn peak(&self) -> usize {
        self.versions
            .iter()
            .filter_map(|v| v.measures)
            .map(|m| m.lines)
            .max()
            .unwrap_or(0)
    }
}

pub fn gather(root: &Path) -> io::Result<Report> {
    let commits = history::commits(root)?;
    let head_time = commits.last().map_or(0, |c| c.time);
    let mut history = History::open(root, head_time - CHANGE_WINDOW_DAYS * 24 * 60 * 60)?;
    let mut overall = Vec::with_capacity(commits.len());
    let mut by_language: Vec<Vec<Option<Summary>>> =
        language::ALL.iter().map(|_| Vec::new()).collect();
    let mut head = Vec::new();
    for commit in &commits {
        let files = history.file_measures(commit)?;
        let measures: Vec<Measures> = files.iter().map(|(_, measures)| *measures).collect();
        overall.push(Summary::new(&measures));
        for (points, summary) in by_language.iter_mut().zip(stats::by_language(&files)) {
            points.push(summary);
        }
        head = files;
    }
    let mut hotspots: Vec<Hotspot> = head
        .into_iter()
        .filter_map(|(path, measures)| {
            let changes = *history.changes().get(&path)?;
            Some(Hotspot {
                path,
                complexity: measures.complexity,
                changes,
            })
        })
        .collect();
    // Ties are broken by path so the order is deterministic.
    hotspots.sort_by(|a, b| b.score().cmp(&a.score()).then(a.path.cmp(&b.path)));
    // Duplicates come from the working tree rather than HEAD, because parsing
    // reuses the same walk as `workbench dupes`.
    let groups = dupes::find(root)?;
    let group_language = |group: &Group| {
        group
            .copies
            .first()
            .and_then(|copy| language::for_path(&copy.path))
            .map(|l| l.name())
    };

    let mut languages: Vec<Section> = language::ALL
        .iter()
        .zip(by_language)
        .filter(|(_, points)| points.iter().any(Option::is_some))
        .map(|(lang, points)| {
            Section::new(
                lang.name(),
                points,
                hotspots.iter().filter(|h| {
                    language::for_path(&h.path).is_some_and(|l| l.name() == lang.name())
                }),
                groups
                    .iter()
                    .filter(|g| group_language(g) == Some(lang.name())),
            )
        })
        .collect();
    languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
    let mut sections = vec![Section::new(
        "All files",
        overall,
        hotspots
            .iter()
            .filter(|h| language::for_path(&h.path).is_some_and(|l| l.is_code())),
        groups.iter(),
    )];
    sections.extend(languages);

    let versions = history.into_versions();
    let uncommitted = groups
        .iter()
        .flat_map(|g| &g.copies)
        .filter(|copy| {
            versions
                .get(&copy.path)
                .and_then(|v| v.last())
                .is_none_or(|v| v.measures.is_none())
        })
        .filter_map(|copy| {
            let measures = files::measure(&copy.path, &fs::read(root.join(&copy.path)).ok()?)?;
            Some((copy.path.clone(), measures))
        })
        .collect();

    let mut sources: HashMap<&Path, String> = HashMap::new();
    let snippets = groups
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
        .collect();

    Ok(Report {
        name: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        commits,
        sections,
        hotspots,
        groups,
        versions,
        uncommitted,
        snippets,
    })
}

impl Section {
    fn new<'a>(
        name: &'static str,
        points: Vec<Option<Summary>>,
        hotspots: impl Iterator<Item = &'a Hotspot>,
        groups: impl Iterator<Item = &'a Group>,
    ) -> Section {
        let hotspots: Vec<&Hotspot> = hotspots.collect();
        let groups: Vec<&Group> = groups.collect();
        Section {
            name,
            points,
            hotspot_count: hotspots.len(),
            group_count: groups.len(),
            duplicated_lines: groups.iter().map(|g| g.duplicated_lines()).sum(),
            hotspots: hotspots.into_iter().take(TOP_FILES).cloned().collect(),
            dupes: groups.into_iter().take(TOP_FILES).cloned().collect(),
        }
    }

    fn files_at_head(&self) -> usize {
        self.points
            .last()
            .and_then(Option::as_ref)
            .map_or(0, |s| s.files)
    }

    /// Metrics with a value at some commit, so sections like Markdown don't
    /// show metrics that need a parser.
    pub fn metrics(&self) -> impl Iterator<Item = &'static Metric> + '_ {
        METRICS.iter().filter(|metric| {
            self.points
                .iter()
                .flatten()
                .any(|s| (metric.value)(s).is_some())
        })
    }
}

impl Report {
    /// `None` unless `path`, relative to the repo root, is a file workbench
    /// analyses at HEAD, or an uncommitted file holding a duplicate copy.
    pub fn file(&self, path: &Path) -> Option<FileReport<'_>> {
        let (path, versions, measures) = match self.versions.get_key_value(path) {
            Some((path, versions)) if versions.last().is_some_and(|v| v.measures.is_some()) => {
                (path, versions.as_slice(), versions.last()?.measures?)
            }
            _ => {
                let (path, measures) = self.uncommitted.get_key_value(path)?;
                (path, &[][..], *measures)
            }
        };
        let rank = self.hotspots.iter().position(|h| h.path == *path);
        Some(FileReport {
            path,
            language: language::for_path(path).map(|l| l.name()),
            measures,
            changes: rank.map_or(0, |i| self.hotspots[i].changes),
            rank: rank.map(|i| i + 1),
            versions,
            dupes: self
                .groups
                .iter()
                .filter(|g| g.copies.iter().any(|c| c.path == *path))
                .collect(),
        })
    }

    /// The code of up to `SHOWN_COPIES` of the group's copies, in copy order.
    pub fn snippets(&self, group: &Group) -> &[String] {
        self.snippets
            .get(&group.fingerprint)
            .map_or(&[], Vec::as_slice)
    }

    /// Files shown in any section's tables that have a `FileReport`.
    pub fn highlighted_files(&self) -> BTreeSet<&Path> {
        self.sections
            .iter()
            .flat_map(|s| {
                let hotspots = s.hotspots.iter().map(|h| h.path.as_path());
                let copies = s.dupes.iter().flat_map(|g| g.copies.iter());
                hotspots.chain(copies.map(|c| c.path.as_path()))
            })
            .filter(|path| self.file(path).is_some())
            .collect()
    }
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

pub fn format_value(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value}")
    } else {
        format!("{value:.1}")
    }
}
