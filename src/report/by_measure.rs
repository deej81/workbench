// Each measure on its own: its limits, the readings over them now and over
// history, and its worst readings, so the report can show measures the way the
// README introduces them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::config::{Command, Measure};
use crate::measures::{self, Health, Values};

/// Worst readings listed for each measure.
pub const SHOWN_WORST: usize = 10;

/// Readings over a measure's limits. A reading over `fail` counts only there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub over_warn: usize,
    pub over_fail: usize,
}

/// One measure, at HEAD and over history.
pub struct MeasureReport {
    pub name: Rc<str>,
    pub measure: Measure,
    pub now: Counts,
    /// The debt it adds across files at HEAD.
    pub debt: usize,
    /// Its readings over `warn` at HEAD, highest first.
    pub worst: Vec<Worst>,
    /// One per commit, `None` where it failed on a file there, as the counts
    /// would undercount.
    pub history: Vec<Option<Counts>>,
    /// For a repo's own measures, their values summed over files, one per
    /// commit, so a count being burned down shows even below `warn`.
    pub totals: Option<Vec<Option<usize>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worst {
    pub path: PathBuf,
    /// `None` for a value of the whole file.
    pub function: Option<String>,
    pub value: usize,
}

/// Gathers each measure's counts commit by commit.
pub(super) struct Tracker {
    name: Rc<str>,
    measure: Measure,
    history: Vec<Option<Counts>>,
    totals: Option<Vec<Option<usize>>>,
}

pub(super) fn trackers(measures: &BTreeMap<String, Measure>, commits: usize) -> Vec<Tracker> {
    measures
        .iter()
        .map(|(name, measure)| Tracker {
            name: name.as_str().into(),
            measure: measure.clone(),
            history: Vec::with_capacity(commits),
            totals: matches!(measure.command, Command::Script(_))
                .then(|| Vec::with_capacity(commits)),
        })
        .collect()
}

impl Tracker {
    /// The files at one commit, by their health.
    pub(super) fn add(&mut self, healths: &[Option<&Rc<Health>>]) {
        let failed = healths
            .iter()
            .flatten()
            .any(|h| h.errors.iter().any(|e| e.measure == self.name));
        let values = || values(&self.name, healths.iter().flatten().map(|h| &***h));
        self.history.push((!failed).then(|| {
            let mut counts = Counts::default();
            for value in values() {
                counts.add(&self.measure, value);
            }
            counts
        }));
        if let Some(totals) = &mut self.totals {
            totals.push((!failed).then(|| values().sum()));
        }
    }

    /// The report on this measure, with `head` as each file at HEAD and its
    /// health.
    pub(super) fn finish(self, head: &[(&Path, &Health)]) -> MeasureReport {
        let mut now = Counts::default();
        let mut debt = 0;
        let mut worst = Vec::new();
        for (path, health) in head {
            for (function, value) in named_values(&self.name, health) {
                now.add(&self.measure, value);
                debt += measures::cost(&self.measure, value);
                if value > self.measure.warn {
                    worst.push(Worst {
                        path: path.to_path_buf(),
                        function,
                        value,
                    });
                }
            }
        }
        worst.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.path.cmp(&b.path)));
        worst.truncate(SHOWN_WORST);
        MeasureReport {
            name: self.name,
            measure: self.measure,
            now,
            debt,
            worst,
            history: self.history,
            totals: self.totals,
        }
    }
}

impl Counts {
    fn add(&mut self, measure: &Measure, value: usize) {
        if value > measure.fail {
            self.over_fail += 1;
        } else if value > measure.warn {
            self.over_warn += 1;
        }
    }
}

/// Every value `measure` has in `healths`.
fn values<'a>(
    measure: &'a str,
    healths: impl Iterator<Item = &'a Health> + 'a,
) -> impl Iterator<Item = usize> + 'a {
    healths.flat_map(move |health| named_values(measure, health).map(|(_, value)| value))
}

/// Each value of `measure` in `health`, with the function it's of, shown by
/// name or by its first line where it has none.
fn named_values<'a>(
    measure: &'a str,
    health: &'a Health,
) -> impl Iterator<Item = (Option<String>, usize)> + 'a {
    health
        .readings
        .iter()
        .filter(move |reading| &*reading.measure == measure)
        .flat_map(|reading| match &reading.values {
            Values::File(value) => vec![(None, *value)],
            Values::Functions(functions) => functions
                .iter()
                .map(|f| {
                    let shown = f
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("(line {})", f.lines.start()));
                    (Some(shown), f.value)
                })
                .collect(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measures::{FunctionValue, PluginError, Reading};

    fn measure(command: Command) -> BTreeMap<String, Measure> {
        BTreeMap::from([(
            "m".to_string(),
            Measure {
                about: String::new(),
                command,
                paths: Vec::new(),
                ignore: Vec::new(),
                warn: 10,
                fail: 20,
                warn_cost: 1,
                fail_cost: 3,
            },
        )])
    }

    fn functions(values: &[(&str, usize)]) -> Rc<Health> {
        Rc::new(Health {
            debt: Some(0),
            readings: vec![Reading {
                measure: "m".into(),
                values: Values::Functions(
                    values
                        .iter()
                        .map(|&(name, value)| FunctionValue {
                            name: Some(name.to_string()),
                            lines: 1..=1,
                            value,
                        })
                        .collect(),
                ),
            }],
            errors: Vec::new(),
        })
    }

    #[test]
    fn counts_readings_over_each_limit_and_lists_the_worst() {
        let mut tracker = trackers(&measure(Command::BuiltIn("function-lines")), 2).remove(0);
        let (a, b) = (functions(&[("f", 5), ("g", 15)]), functions(&[("h", 25)]));
        tracker.add(&[Some(&a)]);
        tracker.add(&[Some(&a), Some(&b), None]);
        let report = tracker.finish(&[(Path::new("a.rs"), &a), (Path::new("b.rs"), &b)]);

        let counts = |over_warn, over_fail| Counts {
            over_warn,
            over_fail,
        };
        assert_eq!(report.history, [Some(counts(1, 0)), Some(counts(1, 1))]);
        assert_eq!(report.now, counts(1, 1));
        assert_eq!(report.debt, 4);
        assert_eq!(
            report
                .worst
                .iter()
                .map(|w| (w.path.to_str().unwrap(), w.function.as_deref(), w.value))
                .collect::<Vec<_>>(),
            [("b.rs", Some("h"), 25), ("a.rs", Some("g"), 15)]
        );
        assert_eq!(report.totals, None);
    }

    #[test]
    fn a_plugin_is_totalled_and_unknown_where_it_failed() {
        let mut tracker = trackers(&measure(Command::Script("x".to_string())), 2).remove(0);
        let file = |value| {
            Rc::new(Health {
                debt: Some(0),
                readings: vec![Reading {
                    measure: "m".into(),
                    values: Values::File(value),
                }],
                errors: Vec::new(),
            })
        };
        let failed = Rc::new(Health {
            debt: None,
            readings: Vec::new(),
            errors: vec![PluginError {
                measure: "m".into(),
                message: String::new(),
            }],
        });
        let (a, b) = (file(3), file(12));
        tracker.add(&[Some(&a), Some(&b)]);
        tracker.add(&[Some(&a), Some(&failed)]);
        let report = tracker.finish(&[]);

        assert_eq!(report.totals, Some(vec![Some(15), None]));
        assert_eq!(report.history[1], None);
    }
}
