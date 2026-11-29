use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use crate::config::{self, Measure};
use crate::git::{self, Commit};
use crate::language;
use crate::measures::built_in::Measures;
use crate::measures::history::{History, Version};
use crate::measures::stats::Summary;
use crate::measures::{Health, PluginError};
use crate::tools;
use crate::tools::coupling;
use crate::tools::dupes::{self, Group, Namesakes};
use crate::tools::layout;
use by_measure::MeasureReport;
use debt::{Cause, Trend, MIN_DEBT_CHANGE};
use points::Points;

pub mod by_measure;
mod copies;
pub mod debt;
pub mod html;
mod points;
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
pub const METRICS: [Metric; 7] = [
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
    /// The first of `commits` in the hotspot window.
    pub first_in_window: usize,
    /// Debt per 1,000 lines, one per commit, `None` where no file had debt
    /// worked out.
    pub debt: Vec<Option<f64>>,
    /// Each `[[measure]]`, in name order.
    pub measure_reports: Vec<MeasureReport>,
    /// Statistics: all files first, then each language with the most files
    /// first.
    pub sections: Vec<Section>,
    pub hotspot_config: config::Hotspots,
    /// Every file at HEAD changed in the window at least `min_changes` times,
    /// that has debt, highest priority first.
    pub hotspots: Vec<Hotspot>,
    /// Listed files whose debt rose by at least `MIN_DEBT_CHANGE` over the
    /// window, most first.
    pub getting_worse: Vec<Trend>,
    /// Listed files whose debt fell by at least `MIN_DEBT_CHANGE` over the
    /// window, most first.
    pub getting_better: Vec<Trend>,
    pub groups: Vec<Group>,
    pub namesakes: Vec<Namesakes>,
    pub layout: Vec<layout::Group>,
    pub coupling: Vec<coupling::Pair>,
    /// Reviews matching no finding now, which can be removed.
    pub stale_reviews: usize,
    measures: BTreeMap<String, Measure>,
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

/// What `validate --warn` would find at HEAD: readings over each limit, and
/// findings from every tool, including those the config leaves out of
/// `validate`.
pub struct Status {
    pub failures: usize,
    pub warnings: usize,
    pub tool_findings: usize,
    pub stale_reviews: usize,
}

#[derive(Clone)]
pub struct Hotspot {
    pub path: PathBuf,
    /// The file's debt now.
    pub debt: usize,
    pub changes: usize,
    /// The readings that make up its debt.
    pub causes: Vec<Cause>,
}

impl Hotspot {
    /// Changes × debt: code that's hard to work with and keeps changing.
    pub fn priority(&self) -> usize {
        self.changes * self.debt
    }
}

/// A repo's own measure that failed on a file version, which is left without debt.
pub struct PluginFailure<'a> {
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

    /// Each version's debt, oldest first, leaving out those a plugin failed on.
    pub fn debts(&self) -> impl Iterator<Item = (&Version, usize)> {
        self.versions
            .iter()
            .filter_map(|v| Some((v, v.health.as_ref()?.debt?)))
    }

    /// The highest debt, at its first version to have it.
    pub fn highest(&self) -> Option<(&Version, usize)> {
        self.debts()
            .fold(None, |highest, (version, debt)| match highest {
                Some((_, high)) if high >= debt => highest,
                _ => Some((version, debt)),
            })
    }

    pub fn health(&self) -> Option<&Health> {
        self.versions.last()?.health.as_deref()
    }
}

pub fn gather(root: &Path) -> io::Result<Report> {
    let commits = git::commits(root)?;
    let hotspot_config = config::hotspots(root)?;
    let measures = config::measures(root)?;
    let window_start = window_start(&commits, hotspot_config);
    let mut history = History::open(root, window_start)?;
    let (points, head) = Points::measure(&mut history, &commits, &measures)?;
    let changes = history.changes().clone();
    let versions = history.into_versions();
    let (debt, trackers, sections) = points.into_parts();
    let head_health: Vec<(&Path, &Health)> = head
        .iter()
        .filter_map(|(path, _)| {
            Some((
                path.as_path(),
                versions.get(path)?.last()?.health.as_deref()?,
            ))
        })
        .collect();
    let measure_reports = trackers
        .into_iter()
        .map(|tracker| tracker.finish(&head_health))
        .collect();
    let hotspots = hotspots(head, &changes, &versions, hotspot_config, &measures);
    let first_in_window = commits.partition_point(|c| c.time < window_start);
    let (getting_worse, getting_better) = trends(&versions, first_in_window, &measures);
    let (dupes::Found { groups, namesakes }, layout, coupling, stale_reviews) =
        tool_findings(root)?;
    let uncommitted = copies::uncommitted(root, &groups, &versions);
    let snippets = copies::snippets(root, &groups);

    Ok(Report {
        name: repo_name(root),
        commits,
        first_in_window,
        debt,
        measure_reports,
        sections,
        hotspot_config,
        hotspots,
        getting_worse,
        getting_better,
        groups,
        namesakes,
        layout,
        coupling,
        stale_reviews,
        measures,
        changes,
        versions,
        uncommitted,
        snippets,
    })
}

/// Each tool's findings, and how many reviews match none now.
type ToolFindings = (dupes::Found, Vec<layout::Group>, Vec<coupling::Pair>, usize);

/// Tool findings come from the working tree rather than HEAD, because they
/// reuse the same walks as `workbench dupes`, `layout` and `coupling`, and
/// leave out what's been reviewed as they do.
fn tool_findings(root: &Path) -> io::Result<ToolFindings> {
    let tools::All {
        mut dupes,
        layout,
        coupling,
        reviews: _,
        stale,
    } = tools::all(root, |_| Ok(true))?;
    dupes.add_history(root)?;
    Ok((dupes, layout, coupling, stale.len()))
}

fn repo_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// When the hotspot window opens. Measured back from the HEAD commit rather
/// than now, so the fixture reports don't change as time passes.
fn window_start(commits: &[Commit], config: config::Hotspots) -> i64 {
    let head_time = commits.last().map_or(0, |c| c.time);
    head_time - config.window_days as i64 * 24 * 60 * 60
}

fn hotspots(
    head: Vec<(PathBuf, Measures)>,
    changes: &HashMap<PathBuf, usize>,
    versions: &HashMap<PathBuf, Vec<Version>>,
    config: config::Hotspots,
    measures: &BTreeMap<String, Measure>,
) -> Vec<Hotspot> {
    let mut hotspots: Vec<Hotspot> = head
        .into_iter()
        .filter_map(|(path, _)| {
            let changes = *changes
                .get(&path)
                .filter(|&&changes| changes >= config.min_changes)?;
            let health = versions.get(&path)?.last()?.health.as_ref()?;
            let debt = health.debt.filter(|&debt| debt > 0)?;
            Some(Hotspot {
                causes: debt::over_limits(health, measures),
                path,
                debt,
                changes,
            })
        })
        .collect();
    // Ties are broken by path so the order is deterministic.
    hotspots.sort_by(|a, b| {
        b.priority()
            .cmp(&a.priority())
            .then_with(|| a.path.cmp(&b.path))
    });
    hotspots
}

/// Files getting worse and better over the window, each most first.
fn trends(
    versions: &HashMap<PathBuf, Vec<Version>>,
    first_in_window: usize,
    measures: &BTreeMap<String, Measure>,
) -> (Vec<Trend>, Vec<Trend>) {
    let (mut getting_worse, mut getting_better): (Vec<Trend>, Vec<Trend>) =
        debt::trends(versions, first_in_window, measures)
            .into_iter()
            .filter(|trend| trend.change().unsigned_abs() as usize >= MIN_DEBT_CHANGE)
            .partition(|trend| trend.change() > 0);
    getting_worse.sort_by_key(|trend| std::cmp::Reverse(trend.change()));
    getting_better.sort_by_key(|trend| trend.change());
    (getting_worse, getting_better)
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
            .flat_map(|path| self.plugin_errors_in(&self.versions[path]))
            .collect()
    }

    pub fn plugin_errors_in<'a>(
        &'a self,
        versions: &'a [Version],
    ) -> impl Iterator<Item = PluginFailure<'a>> {
        versions.iter().flat_map(move |version| {
            version.health.iter().flat_map(move |health| {
                health.errors.iter().map(move |error| PluginFailure {
                    commit: &self.commits[version.commit],
                    error,
                })
            })
        })
    }

    /// The readings adding to `health`'s debt, most first.
    pub fn over_limits(&self, health: &Health) -> Vec<Cause> {
        debt::over_limits(health, &self.measures)
    }

    /// The code of up to `SHOWN_COPIES` of the group's copies, in copy order.
    pub fn snippets(&self, group: &Group) -> &[String] {
        self.snippets
            .get(&group.fingerprint)
            .map_or(&[], Vec::as_slice)
    }

    /// Hotspots in files that are `debt::listed`.
    pub fn listed_hotspots(&self) -> impl Iterator<Item = &Hotspot> {
        self.hotspots.iter().filter(|h| {
            let health = self
                .versions
                .get(&h.path)
                .and_then(|v| v.last()?.health.as_deref());
            debt::listed(&h.path, health, &self.measures)
        })
    }

    pub fn status(&self) -> Status {
        let layout: usize = self
            .layout
            .iter()
            .map(|g| g.gaps.len() + g.scattered.len())
            .sum();
        Status {
            failures: self.measure_reports.iter().map(|m| m.now.over_fail).sum(),
            warnings: self.measure_reports.iter().map(|m| m.now.over_warn).sum(),
            tool_findings: self.groups.len() + self.namesakes.len() + layout + self.coupling.len(),
            stale_reviews: self.stale_reviews,
        }
    }

    pub fn duplicated_lines(&self) -> usize {
        self.groups.iter().map(Group::duplicated_lines).sum()
    }

    /// Files listed in the HTML report's findings that have a `FileReport`.
    pub fn highlighted_files(&self) -> BTreeSet<&Path> {
        let hotspots = self
            .listed_hotspots()
            .take(SHOWN_FINDINGS)
            .map(|h| h.path.as_path());
        let copies = self
            .groups
            .iter()
            .take(SHOWN_FINDINGS)
            .flat_map(|g| &g.copies)
            .map(|c| c.path.as_path());
        let trends = [&self.getting_worse, &self.getting_better]
            .into_iter()
            .flat_map(|trends| trends.iter().take(SHOWN_FINDINGS))
            .map(|t| t.path.as_path());
        let worst = self
            .measure_reports
            .iter()
            .flat_map(|m| &m.worst)
            .map(|w| w.path.as_path());
        hotspots
            .chain(trends)
            .chain(worst)
            .chain(copies)
            .filter(|path| self.file(path).is_some())
            .collect()
    }
}

pub fn format_value(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value}")
    } else {
        format!("{value:.1}")
    }
}
