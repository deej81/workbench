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
    overall_debt: Vec<Option<f64>>,
    totals: Vec<(Rc<str>, Vec<Option<usize>>)>,
    by_language: Vec<Vec<Option<Summary>>>,
    debt_by_language: Vec<Vec<Option<f64>>>,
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
            overall_debt: Vec::with_capacity(commits),
            totals: plugins,
            by_language: language::ALL.iter().map(|_| Vec::new()).collect(),
            debt_by_language: language::ALL.iter().map(|_| Vec::new()).collect(),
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
        let mut overall_debt = DebtDensity::default();
        let mut language_debt = vec![DebtDensity::default(); language::ALL.len()];
        for ((path, measures), health) in files.iter().zip(healths) {
            overall_debt.add(measures, *health);
            let lang = language::for_path(path)
                .and_then(|lang| language::ALL.iter().position(|l| l.name() == lang.name()));
            if let Some(i) = lang {
                language_debt[i].add(measures, *health);
            }
        }
        self.overall_debt.push(overall_debt.per_thousand_lines());
        for (points, debt) in self.debt_by_language.iter_mut().zip(language_debt) {
            points.push(debt.per_thousand_lines());
        }
    }

    /// All files first, then each language with the most files first.
    pub(super) fn into_sections(self) -> Vec<Section> {
        let mut languages: Vec<Section> = language::ALL
            .iter()
            .zip(self.by_language)
            .zip(self.debt_by_language)
            .filter(|((_, points), _)| points.iter().any(Option::is_some))
            .map(|((lang, points), debt)| Section {
                name: lang.name(),
                points,
                debt,
                totals: Vec::new(),
            })
            .collect();
        languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
        let mut sections = vec![Section {
            name: "All files",
            points: self.overall,
            debt: self.overall_debt,
            totals: self.totals,
        }];
        sections.extend(languages);
        sections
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

    fn health(debt: Option<usize>, locator_uses: Option<usize>) -> Rc<Health> {
        Rc::new(Health {
            debt,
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
    fn the_repo_debt_is_per_thousand_lines_leaving_out_files_without_it() {
        let mut debt = DebtDensity::default();
        debt.add(&lines(900), Some(&health(Some(5), Some(0))));
        debt.add(&lines(100), Some(&health(Some(0), Some(0))));
        debt.add(&lines(1000), Some(&health(None, None)));
        debt.add(&lines(1000), None);

        assert_eq!(debt.per_thousand_lines(), Some(5.0));
        assert_eq!(DebtDensity::default().per_thousand_lines(), None);
    }

    #[test]
    fn a_plugin_total_is_unknown_where_it_failed_on_any_file() {
        let (a, b, failed) = (
            health(Some(1), Some(3)),
            health(Some(1), Some(4)),
            health(None, None),
        );

        assert_eq!(total("locator", &[Some(&a), None, Some(&b)]), Some(7));
        assert_eq!(total("locator", &[Some(&a), Some(&failed)]), None);
        assert_eq!(total("other", &[Some(&a)]), Some(0));
    }
}
