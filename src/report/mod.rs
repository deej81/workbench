use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::config::{self, Measure};
use crate::dupes::{self, Group, Namesakes};
use crate::files::{self, Measures};
use crate::health::{Health, PluginError, Values, BEST_SCORE};
use crate::history::{self, Commit, History, Version};
use crate::language;
use crate::layout;
use crate::stats::{self, Summary};
use scores::{Cause, Trend, MIN_SCORE_CHANGE};

pub mod html;
pub mod scores;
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
    /// The first of `commits` in the hotspot window.
    pub first_in_window: usize,
    /// Metrics: all files first, then each language with the most files first.
    pub sections: Vec<Section>,
    pub hotspot_config: config::Hotspots,
    /// Every file at HEAD changed in the window at least `min_changes` times,
    /// that has lost points, highest score first.
    pub hotspots: Vec<Hotspot>,
    /// Listed files whose score fell by at least `MIN_SCORE_CHANGE` over the
    /// window, most first.
    pub getting_worse: Vec<Trend>,
    /// Listed files whose score rose by at least `MIN_SCORE_CHANGE` over the
    /// window, most first.
    pub getting_better: Vec<Trend>,
    pub groups: Vec<Group>,
    pub namesakes: Vec<Namesakes>,
    pub layout: Vec<layout::Group>,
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
    /// One per commit, `None` where no file was scored.
    pub scores: Vec<Option<f64>>,
    /// Each plugin measure's per-file values summed, one per commit. Only for
    /// all files, as plugins usually target one language anyway.
    pub totals: Vec<(Rc<str>, Vec<Option<usize>>)>,
}

#[derive(Clone)]
pub struct Hotspot {
    pub path: PathBuf,
    /// The file's score now.
    pub health: f64,
    pub changes: usize,
    /// The readings that lost it points.
    pub causes: Vec<Cause>,
}

impl Hotspot {
    pub fn score(&self) -> f64 {
        self.changes as f64 * (BEST_SCORE - self.health)
    }
}

/// A repo's own measure that failed on a file version, which is left unscored.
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

    /// Each scored version's score, oldest first.
    pub fn scores(&self) -> impl Iterator<Item = (&Version, f64)> {
        self.versions
            .iter()
            .filter_map(|v| Some((v, v.health.as_ref()?.score?)))
    }

    /// The lowest score, at its first version to have it.
    pub fn lowest(&self) -> Option<(&Version, f64)> {
        self.scores()
            .fold(None, |lowest, (version, score)| match lowest {
                Some((_, low)) if low <= score => lowest,
                _ => Some((version, score)),
            })
    }

    pub fn health(&self) -> Option<&Health> {
        self.versions.last()?.health.as_deref()
    }
}

pub fn gather(root: &Path) -> io::Result<Report> {
    let commits = history::commits(root)?;
    let head_time = commits.last().map_or(0, |c| c.time);
    let hotspot_config = config::hotspots(root)?;
    let measures = config::measures(root)?;
    // Measured back from the HEAD commit rather than now, so the fixture reports
    // don't change as time passes.
    let window_start = head_time - hotspot_config.window_days as i64 * 24 * 60 * 60;
    let mut history = History::open(root, window_start)?;
    let mut points = Points::new(&measures, commits.len());
    let mut head = Vec::new();
    for commit in &commits {
        let files = history.file_measures(commit)?;
        let healths: Vec<Option<&Rc<Health>>> =
            files.iter().map(|(path, _)| history.health(path)).collect();
        points.add(&files, &healths);
        head = files;
    }
    let changes = history.changes().clone();
    let versions = history.into_versions();
    let hotspots = hotspots(head, &changes, &versions, hotspot_config, &measures);
    let first_in_window = commits.partition_point(|c| c.time < window_start);
    let (getting_worse, getting_better) = trends(&versions, first_in_window, &measures);
    // Duplicates and layout come from the working tree rather than HEAD,
    // because they reuse the same walks as `workbench dupes` and `layout`.
    let mut found = dupes::find(root)?;
    found.add_history(root)?;
    let dupes::Found { groups, namesakes } = found;
    let layout = layout::find(root)?;
    let uncommitted = uncommitted(root, &groups, &versions);
    let snippets = snippets(root, &groups);

    Ok(Report {
        name: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        commits,
        first_in_window,
        sections: points.into_sections(),
        hotspot_config,
        hotspots,
        getting_worse,
        getting_better,
        groups,
        namesakes,
        layout,
        measures,
        changes,
        versions,
        uncommitted,
        snippets,
    })
}

/// Each section's metrics, a point per commit.
struct Points {
    overall: Vec<Option<Summary>>,
    overall_scores: Vec<Option<f64>>,
    totals: Vec<(Rc<str>, Vec<Option<usize>>)>,
    by_language: Vec<Vec<Option<Summary>>>,
    scores_by_language: Vec<Vec<Option<f64>>>,
}

impl Points {
    fn new(measures: &BTreeMap<String, Measure>, commits: usize) -> Self {
        let plugins = measures
            .iter()
            .filter(|(_, m)| matches!(m.command, config::Command::Script(_)))
            .map(|(name, _)| (name.as_str().into(), Vec::with_capacity(commits)))
            .collect();
        Points {
            overall: Vec::with_capacity(commits),
            overall_scores: Vec::with_capacity(commits),
            totals: plugins,
            by_language: language::ALL.iter().map(|_| Vec::new()).collect(),
            scores_by_language: language::ALL.iter().map(|_| Vec::new()).collect(),
        }
    }

    /// The files at one commit, with each one's health.
    fn add(&mut self, files: &[(PathBuf, Measures)], healths: &[Option<&Rc<Health>>]) {
        let measures: Vec<Measures> = files.iter().map(|(_, measures)| *measures).collect();
        self.overall.push(Summary::new(&measures));
        for (plugin, points) in &mut self.totals {
            points.push(total(plugin, healths));
        }
        for (points, summary) in self.by_language.iter_mut().zip(stats::by_language(files)) {
            points.push(summary);
        }
        let mut overall_score = WeightedScore::default();
        let mut language_scores = vec![WeightedScore::default(); language::ALL.len()];
        for ((path, measures), health) in files.iter().zip(healths) {
            overall_score.add(measures, *health);
            let lang = language::for_path(path)
                .and_then(|lang| language::ALL.iter().position(|l| l.name() == lang.name()));
            if let Some(i) = lang {
                language_scores[i].add(measures, *health);
            }
        }
        self.overall_scores.push(overall_score.mean());
        for (points, score) in self.scores_by_language.iter_mut().zip(language_scores) {
            points.push(score.mean());
        }
    }

    /// All files first, then each language with the most files first.
    fn into_sections(self) -> Vec<Section> {
        let mut languages: Vec<Section> = language::ALL
            .iter()
            .zip(self.by_language)
            .zip(self.scores_by_language)
            .filter(|((_, points), _)| points.iter().any(Option::is_some))
            .map(|((lang, points), scores)| Section {
                name: lang.name(),
                points,
                scores,
                totals: Vec::new(),
            })
            .collect();
        languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
        let mut sections = vec![Section {
            name: "All files",
            points: self.overall,
            scores: self.overall_scores,
            totals: self.totals,
        }];
        sections.extend(languages);
        sections
    }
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
            let score = health.score.filter(|&score| score < BEST_SCORE)?;
            Some(Hotspot {
                causes: scores::over_limits(health, measures),
                path,
                health: score,
                changes,
            })
        })
        .collect();
    // Ties are broken by path so the order is deterministic.
    hotspots.sort_by(|a, b| {
        b.score()
            .total_cmp(&a.score())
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
        scores::trends(versions, first_in_window, measures)
            .into_iter()
            .filter(|trend| trend.change().abs() >= MIN_SCORE_CHANGE)
            .partition(|trend| trend.change() < 0.0);
    getting_worse.sort_by(|a, b| a.change().total_cmp(&b.change()));
    getting_better.sort_by(|a, b| b.change().total_cmp(&a.change()));
    (getting_worse, getting_better)
}

/// Measures of files with duplicate copies that aren't in HEAD yet.
fn uncommitted(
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
            let measures = files::measure(&copy.path, &fs::read(root.join(&copy.path)).ok()?)?;
            Some((copy.path.clone(), measures))
        })
        .collect()
}

/// The code of the first few copies in each group, by fingerprint.
fn snippets(root: &Path, groups: &[Group]) -> HashMap<u64, Vec<String>> {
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

    /// The readings costing `health` points, most first.
    pub fn over_limits(&self, health: &Health) -> Vec<Cause> {
        scores::over_limits(health, &self.measures)
    }

    /// The code of up to `SHOWN_COPIES` of the group's copies, in copy order.
    pub fn snippets(&self, group: &Group) -> &[String] {
        self.snippets
            .get(&group.fingerprint)
            .map_or(&[], Vec::as_slice)
    }

    /// Hotspots in files that are `scores::listed`.
    pub fn listed_hotspots(&self) -> impl Iterator<Item = &Hotspot> {
        self.hotspots.iter().filter(|h| {
            let health = self
                .versions
                .get(&h.path)
                .and_then(|v| v.last()?.health.as_deref());
            scores::listed(&h.path, health, &self.measures)
        })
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
        hotspots
            .chain(trends)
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

/// A mean score weighted by lines, so one big low-scoring file isn't hidden
/// by many small clean ones. Unscored files are left out.
#[derive(Default, Clone, Copy)]
struct WeightedScore {
    sum: f64,
    lines: usize,
}

impl WeightedScore {
    fn add(&mut self, measures: &Measures, health: Option<&Rc<Health>>) {
        if let Some(score) = health.and_then(|h| h.score) {
            self.sum += score * measures.lines as f64;
            self.lines += measures.lines;
        }
    }

    fn mean(self) -> Option<f64> {
        (self.lines > 0).then(|| self.sum / self.lines as f64)
    }
}

/// `None` where the measure failed on any file, as the sum would undercount.
fn total(plugin: &str, healths: &[Option<&Rc<Health>>]) -> Option<usize> {
    let mut total = 0;
    for health in healths.iter().flatten() {
        if health.errors.iter().any(|e| &*e.measure == plugin) {
            return None;
        }
        for reading in &health.readings {
            if let (true, Values::File(value)) = (&*reading.measure == plugin, &reading.values) {
                total += value;
            }
        }
    }
    Some(total)
}

/// Always to one decimal, so scores line up and 6.0 doesn't read as rounder
/// than 5.9.
pub fn format_score(score: f64) -> String {
    format!("{score:.1}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::Reading;

    fn health(score: Option<f64>, locator_uses: Option<usize>) -> Rc<Health> {
        Rc::new(Health {
            score,
            readings: locator_uses
                .map(|uses| Reading {
                    measure: "locator".into(),
                    values: Values::File(uses),
                })
                .into_iter()
                .collect(),
            errors: if locator_uses.is_none() {
                vec![PluginError {
                    measure: "locator".into(),
                    message: String::new(),
                }]
            } else {
                Vec::new()
            },
        })
    }

    fn lines(lines: usize) -> Measures {
        Measures {
            lines,
            complexity: 0,
            longest_function: None,
            nesting: None,
        }
    }

    #[test]
    fn the_repo_score_weights_files_by_lines_and_leaves_out_unscored_ones() {
        let mut score = WeightedScore::default();
        score.add(&lines(900), Some(&health(Some(2.0), Some(0))));
        score.add(&lines(100), Some(&health(Some(10.0), Some(0))));
        score.add(&lines(1000), Some(&health(None, None)));
        score.add(&lines(1000), None);

        assert_eq!(score.mean(), Some(2.8));
        assert_eq!(WeightedScore::default().mean(), None);
    }

    #[test]
    fn a_plugin_total_is_unknown_where_it_failed_on_any_file() {
        let (a, b, failed) = (
            health(Some(9.0), Some(3)),
            health(Some(9.0), Some(4)),
            health(None, None),
        );

        assert_eq!(total("locator", &[Some(&a), None, Some(&b)]), Some(7));
        assert_eq!(total("locator", &[Some(&a), Some(&failed)]), None);
        assert_eq!(total("other", &[Some(&a)]), Some(0));
    }
}
