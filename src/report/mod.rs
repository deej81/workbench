use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::config;
use crate::dupes::{self, Group};
use crate::files::{self, Measures};
use crate::health::PluginError;
use crate::history::{self, Commit, History, Version};
use crate::language;
use crate::layout;
use crate::stats::{self, Summary};

pub mod html;
pub mod text;

/// Findings the text report lists of each kind, to keep agents' token cost down.
pub const TOP_FINDINGS: usize = 5;
/// Findings the HTML report lists of each kind. A tab has room for more than
/// the text, but every listed file gets its own page.
pub const SHOWN_FINDINGS: usize = 25;
// Enough to compare by eye; groups with dozens of copies would swamp the page.
pub const SHOWN_COPIES: usize = 4;
// Enough to tell one broken measure from many, without one listing them all.
pub const SHOWN_PLUGIN_ERRORS: usize = 3;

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
    /// Metrics: all files first, then each language with the most files first.
    pub sections: Vec<Section>,
    pub hotspot_config: config::Hotspots,
    /// Every file at HEAD changed in the window at least `min_changes` times,
    /// highest score first.
    pub hotspots: Vec<Hotspot>,
    pub groups: Vec<Group>,
    pub layout: Vec<layout::Group>,
    /// Commits in the window that changed each file, since any rewrite.
    changes: HashMap<PathBuf, usize>,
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

/// A repo's own measure that failed on a file version, which is left unscored.
pub struct PluginFailure<'a> {
    pub path: &'a Path,
    /// Where the version was first seen.
    pub commit: &'a Commit,
    pub error: &'a PluginError,
}

/// What the report knows about one file at HEAD.
pub struct FileReport<'a> {
    pub path: &'a Path,
    pub language: Option<&'static str>,
    pub measures: Measures,
    /// Commits in the window that changed it, since any rewrite.
    pub changes: usize,
    /// 1-based position in `Report::hotspots`, if it's there.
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
    let hotspot_config = config::hotspots(root)?;
    // Measured back from the HEAD commit rather than now, so the fixture reports
    // don't change as time passes.
    let window_start = head_time - hotspot_config.window_days as i64 * 24 * 60 * 60;
    let mut history = History::open(root, window_start)?;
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
            let changes = *history
                .changes()
                .get(&path)
                .filter(|&&changes| changes >= hotspot_config.min_changes)?;
            Some(Hotspot {
                path,
                complexity: measures.complexity,
                changes,
            })
        })
        .collect();
    // Ties are broken by path so the order is deterministic.
    hotspots.sort_by(|a, b| b.score().cmp(&a.score()).then(a.path.cmp(&b.path)));
    // Duplicates and layout come from the working tree rather than HEAD,
    // because they reuse the same walks as `workbench dupes` and `layout`.
    let groups = dupes::find(root)?;
    let layout = layout::find(root)?;

    let mut languages: Vec<Section> = language::ALL
        .iter()
        .zip(by_language)
        .filter(|(_, points)| points.iter().any(Option::is_some))
        .map(|(lang, points)| Section {
            name: lang.name(),
            points,
        })
        .collect();
    languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
    let mut sections = vec![Section {
        name: "All files",
        points: overall,
    }];
    sections.extend(languages);

    let changes = history.changes().clone();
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
        hotspot_config,
        hotspots,
        groups,
        layout,
        changes,
        versions,
        uncommitted,
        snippets,
    })
}

impl Section {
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
            changes: self.changes.get(path).copied().unwrap_or(0),
            rank: rank.map(|i| i + 1),
            versions,
            dupes: self
                .groups
                .iter()
                .filter(|g| g.copies.iter().any(|c| c.path == *path))
                .collect(),
        })
    }

    /// Every repo measure that failed on a version of a file, files in path
    /// order and each oldest first.
    pub fn plugin_errors(&self) -> Vec<PluginFailure<'_>> {
        let mut paths: Vec<&PathBuf> = self.versions.keys().collect();
        paths.sort();
        paths
            .into_iter()
            .flat_map(|path| self.plugin_errors_in(path, &self.versions[path]))
            .collect()
    }

    pub fn plugin_errors_in<'a>(
        &'a self,
        path: &'a Path,
        versions: &'a [Version],
    ) -> impl Iterator<Item = PluginFailure<'a>> {
        versions.iter().flat_map(move |version| {
            version.health.iter().flat_map(move |health| {
                health.errors.iter().map(move |error| PluginFailure {
                    path,
                    commit: &self.commits[version.commit],
                    error,
                })
            })
        })
    }

    /// The code of up to `SHOWN_COPIES` of the group's copies, in copy order.
    pub fn snippets(&self, group: &Group) -> &[String] {
        self.snippets
            .get(&group.fingerprint)
            .map_or(&[], Vec::as_slice)
    }

    /// Hotspots in code, leaving out files like Markdown whose indentation
    /// isn't complexity.
    pub fn code_hotspots(&self) -> impl Iterator<Item = &Hotspot> {
        self.hotspots
            .iter()
            .filter(|h| language::for_path(&h.path).is_some_and(|l| l.is_code()))
    }

    pub fn duplicated_lines(&self) -> usize {
        self.groups.iter().map(Group::duplicated_lines).sum()
    }

    /// Files listed in the HTML report's findings that have a `FileReport`.
    pub fn highlighted_files(&self) -> BTreeSet<&Path> {
        let hotspots = self
            .code_hotspots()
            .take(SHOWN_FINDINGS)
            .map(|h| h.path.as_path());
        let copies = self
            .groups
            .iter()
            .take(SHOWN_FINDINGS)
            .flat_map(|g| &g.copies)
            .map(|c| c.path.as_path());
        hotspots
            .chain(copies)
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
