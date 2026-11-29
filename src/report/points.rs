use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

use super::by_measure::{self, Tracker};
use super::Section;
use crate::config::Measure;
use crate::git::Commit;
use crate::language;
use crate::measures::built_in::Measures;
use crate::measures::history::History;
use crate::measures::stats::{self, Summary};
use crate::measures::Health;

/// A point per commit: the repo's debt, each measure's readings over its
/// limits, and each section's statistics.
pub(super) struct Points {
    debt: Vec<Option<f64>>,
    measures: Vec<Tracker>,
    overall: Vec<Option<Summary>>,
    by_language: Vec<Vec<Option<Summary>>>,
}

impl Points {
    /// Every commit's points, with the files at the last one.
    pub(super) fn measure(
        history: &mut History,
        commits: &[Commit],
        measures: &BTreeMap<String, Measure>,
    ) -> io::Result<(Points, Vec<(PathBuf, Measures)>)> {
        let mut points = Points {
            debt: Vec::with_capacity(commits.len()),
            measures: by_measure::trackers(measures, commits.len()),
            overall: Vec::with_capacity(commits.len()),
            by_language: language::ALL.iter().map(|_| Vec::new()).collect(),
        };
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

    /// The files at one commit, with each one's health.
    fn add(&mut self, files: &[(PathBuf, Measures)], healths: &[Option<&Rc<Health>>]) {
        let measures: Vec<Measures> = files.iter().map(|(_, measures)| *measures).collect();
        self.overall.push(Summary::new(&measures));
        for (points, summary) in self.by_language.iter_mut().zip(stats::by_language(files)) {
            points.push(summary);
        }
        let mut debt = DebtDensity::default();
        for ((_, measures), health) in files.iter().zip(healths) {
            debt.add(measures, *health);
        }
        self.debt.push(debt.per_thousand_lines());
        for tracker in &mut self.measures {
            tracker.add(healths);
        }
    }

    /// The repo's debt per 1,000 lines, each measure's tracker, and the
    /// statistics: all files first, then each language with the most files
    /// first.
    pub(super) fn into_parts(self) -> (Vec<Option<f64>>, Vec<Tracker>, Vec<Section>) {
        let mut languages: Vec<Section> = language::ALL
            .iter()
            .zip(self.by_language)
            .filter(|(_, points)| points.iter().any(Option::is_some))
            .map(|(lang, points)| Section {
                name: lang.name(),
                points,
            })
            .collect();
        languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
        let mut sections = vec![Section {
            name: "All files",
            points: self.overall,
        }];
        sections.extend(languages);
        (self.debt, self.measures, sections)
    }
}

/// Debt per 1,000 lines, so the repo's figure doesn't rise just because it
/// grew. Files without debt worked out, as a plugin failed on them, are left
/// out.
#[derive(Default, Clone, Copy)]
struct DebtDensity {
    debt: usize,
    lines: usize,
}

impl DebtDensity {
    fn add(&mut self, measures: &Measures, health: Option<&Rc<Health>>) {
        if let Some(debt) = health.and_then(|h| h.debt) {
            self.debt += debt;
            self.lines += measures.lines;
        }
    }

    fn per_thousand_lines(self) -> Option<f64> {
        (self.lines > 0).then(|| self.debt as f64 * 1000.0 / self.lines as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measures::PluginError;

    fn health(debt: Option<usize>) -> Rc<Health> {
        Rc::new(Health {
            debt,
            readings: Vec::new(),
            errors: if debt.is_none() {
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
    fn the_repo_debt_is_per_thousand_lines_leaving_out_files_without_it() {
        let mut debt = DebtDensity::default();
        debt.add(&lines(900), Some(&health(Some(5))));
        debt.add(&lines(100), Some(&health(Some(0))));
        debt.add(&lines(1000), Some(&health(None)));
        debt.add(&lines(1000), None);

        assert_eq!(debt.per_thousand_lines(), Some(5.0));
        assert_eq!(DebtDensity::default().per_thousand_lines(), None);
    }
}
