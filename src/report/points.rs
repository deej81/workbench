use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

use super::Section;
use crate::config::{self, Measure};
use crate::git::Commit;
use crate::language;
use crate::measures::built_in::Measures;
use crate::measures::history::History;
use crate::measures::stats::{self, Summary};
use crate::measures::{Health, Values};

/// Each section's metrics, a point per commit.
pub(super) struct Points {
    overall: Vec<Option<Summary>>,
    overall_scores: Vec<Option<f64>>,
    totals: Vec<(Rc<str>, Vec<Option<usize>>)>,
    by_language: Vec<Vec<Option<Summary>>>,
    scores_by_language: Vec<Vec<Option<f64>>>,
}

impl Points {
    /// Every commit's points, with the files at the last one.
    pub(super) fn measure(
        history: &mut History,
        commits: &[Commit],
        measures: &BTreeMap<String, Measure>,
    ) -> io::Result<(Points, Vec<(PathBuf, Measures)>)> {
        let mut points = Points::new(measures, commits.len());
        let mut head = Vec::new();
        for commit in commits {
            let files = history.file_measures(commit)?;
            let healths: Vec<Option<&Rc<Health>>> =
                files.iter().map(|(path, _)| history.health(path)).collect();
            points.add(&files, &healths);
            head = files;
        }
        Ok((points, head))
    }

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
    pub(super) fn into_sections(self) -> Vec<Section> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measures::{PluginError, Reading};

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
