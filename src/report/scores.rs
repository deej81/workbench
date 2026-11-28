// What moved file scores. A score is always shown beside the readings that
// moved it, as a number alone doesn't say what to fix.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::config::{Command, Measure};
use crate::language;
use crate::measures::history::Version;
use crate::measures::{self, Health, Values};

/// Readings shown beside each score, to keep reports short.
pub const SHOWN_CAUSES: usize = 3;
/// Files whose score moved less than this over the window aren't listed as
/// getting worse or better.
pub const MIN_SCORE_CHANGE: f64 = 0.5;

/// A reading that moved a score.
#[derive(Debug, Clone, PartialEq)]
pub struct Cause {
    pub measure: Rc<str>,
    /// The function, `None` for a value of the whole file.
    pub function: Option<String>,
    /// `None` where the reading is new, or where only its value now matters.
    pub from: Option<usize>,
    /// `None` where the reading is gone.
    pub to: Option<usize>,
    /// Points it costs the score, or for a change, how many more than before.
    pub cost: f64,
}

/// A file's score at the start of the hotspot window and now.
pub struct Trend {
    pub path: PathBuf,
    pub from: f64,
    pub to: f64,
    /// Commits in the window that changed it.
    pub commits: usize,
    /// Those that moved its score the same way it moved overall.
    pub causes: Vec<Cause>,
}

impl Trend {
    /// Between the scores as shown, to one decimal, so it adds up for readers.
    pub fn change(&self) -> f64 {
        // In whole tenths first, so a change of 0.5 isn't 0.49999.
        let tenths = |score: f64| (score * 10.0).round();
        (tenths(self.to) - tenths(self.from)) / 10.0
    }
}

/// Whether a file belongs in hotspots and trends: code, or any file one of the
/// repo's own measures applies to, as the repo wrote it for files it cares
/// about. Other files, like docs, change often by design.
pub fn listed(path: &Path, health: Option<&Health>, measures: &BTreeMap<String, Measure>) -> bool {
    let plugin = |measure: &Rc<str>| {
        measures
            .get(&**measure)
            .is_some_and(|m| matches!(m.command, Command::Script(_)))
    };
    language::for_path(path).is_some_and(|l| l.is_code())
        || health.is_some_and(|health| {
            health.readings.iter().any(|r| plugin(&r.measure))
                || health.errors.iter().any(|e| plugin(&e.measure))
        })
}

/// The readings costing `health` points, most first.
pub fn over_limits(health: &Health, measures: &BTreeMap<String, Measure>) -> Vec<Cause> {
    let mut causes: Vec<Cause> = costs(health, measures)
        .into_iter()
        .filter(|(_, costing)| costing.cost > 0.0)
        .map(|((measure, _), costing)| Cause {
            measure,
            function: costing.function,
            from: None,
            to: Some(costing.value),
            cost: costing.cost,
        })
        .collect();
    sort(&mut causes);
    causes
}

/// The readings whose cost changed from `before` to `after`, those that moved
/// the score most first.
fn moved(before: &Health, after: &Health, measures: &BTreeMap<String, Measure>) -> Vec<Cause> {
    let before = costs(before, measures);
    let after = costs(after, measures);
    let keys: BTreeSet<&Key> = before.keys().chain(after.keys()).collect();
    let mut causes: Vec<Cause> = keys
        .into_iter()
        .filter_map(|key| {
            let (was, now) = (before.get(key), after.get(key));
            let cost = now.map_or(0.0, |c| c.cost) - was.map_or(0.0, |c| c.cost);
            (cost != 0.0).then(|| Cause {
                measure: key.0.clone(),
                function: now.or(was).and_then(|c| c.function.clone()),
                from: was.map(|c| c.value),
                to: now.map(|c| c.value),
                cost,
            })
        })
        .collect();
    causes.sort_by(|a, b| {
        b.cost
            .abs()
            .total_cmp(&a.cost.abs())
            .then_with(|| (&a.measure, &a.function).cmp(&(&b.measure, &b.function)))
    });
    causes
}

fn sort(causes: &mut [Cause]) {
    causes.sort_by(|a, b| {
        b.cost
            .total_cmp(&a.cost)
            .then_with(|| (&a.measure, &a.function).cmp(&(&b.measure, &b.function)))
    });
}

/// A function by `measures::by_name`, so the report pairs functions across
/// versions as check does. `None` for a value of the whole file.
type Key = (Rc<str>, Option<(Option<String>, usize)>);

struct Costing {
    value: usize,
    cost: f64,
    /// The function as shown: its name, or its first line where it has none.
    function: Option<String>,
}

/// Each reading's value and its cost to the score, by measure and function.
fn costs(health: &Health, measures: &BTreeMap<String, Measure>) -> BTreeMap<Key, Costing> {
    let mut costs = BTreeMap::new();
    for reading in &health.readings {
        let Some(measure) = measures.get(&*reading.measure) else {
            continue;
        };
        let costing = |value: usize, function: Option<String>| Costing {
            value,
            cost: measures::cost(measure, value),
            function,
        };
        match &reading.values {
            Values::File(value) => {
                costs.insert((reading.measure.clone(), None), costing(*value, None));
            }
            Values::Functions(functions) => {
                for ((name, nth), function) in measures::by_name(functions) {
                    let shown = name.map_or_else(
                        || format!("(line {})", function.lines.start()),
                        str::to_string,
                    );
                    costs.insert(
                        (
                            reading.measure.clone(),
                            Some((name.map(str::to_string), nth)),
                        ),
                        costing(function.value, Some(shown)),
                    );
                }
            }
        }
    }
    costs
}

/// Files at HEAD that are `listed`, whose score moved over the window: from
/// the start of the window, or from when the file was added within it, to
/// now. Versions left unscored by a failing plugin give way to the nearest
/// scored one.
pub fn trends(
    versions: &HashMap<PathBuf, Vec<Version>>,
    first_in_window: usize,
    measures: &BTreeMap<String, Measure>,
) -> Vec<Trend> {
    let scored = |v: &&Version| v.health.as_ref().is_some_and(|h| h.score.is_some());
    let mut trends: Vec<Trend> = versions
        .iter()
        .filter(|(path, versions)| {
            let health = versions.last().and_then(|v| v.health.as_deref());
            listed(path, health, measures)
        })
        .filter(|(_, versions)| versions.last().is_some_and(|v| v.measures.is_some()))
        .filter_map(|(path, versions)| {
            let (before, within) =
                versions.split_at(versions.partition_point(|v| v.commit < first_in_window));
            let start = before
                .iter()
                .rev()
                .find(scored)
                .or_else(|| within.iter().find(scored))?;
            let end = within.iter().rev().find(scored)?;
            if std::ptr::eq(start, end) {
                return None;
            }
            let (start, end) = (start.health.as_ref()?, end.health.as_ref()?);
            let (from, to) = (start.score?, end.score?);
            let causes = moved(start, end, measures)
                .into_iter()
                .filter(|cause| cause.cost.signum() == -(to - from).signum())
                .collect();
            Some(Trend {
                path: path.clone(),
                from,
                to,
                commits: within.iter().filter(|v| v.measures.is_some()).count(),
                causes,
            })
        })
        .collect();
    trends.sort_by(|a, b| a.path.cmp(&b.path));
    trends
}

/// The causes grouped by measure, a line each, like
/// `function_lines: gather 82 → 124, render new → 60` as `changes`, or
/// `function_lines: gather 124, render 60` as values now.
pub fn describe(causes: &[Cause], changes: bool) -> Vec<String> {
    let mut lines: Vec<(&str, String)> = Vec::new();
    for cause in causes.iter().take(SHOWN_CAUSES) {
        let value = |value: Option<usize>, missing: &str| {
            value.map_or(missing.to_string(), |v| v.to_string())
        };
        let mut part = cause.function.clone().map_or(String::new(), |f| f + " ");
        if changes {
            let _ = write!(part, "{} → ", value(cause.from, "new"));
        }
        part.push_str(&value(cause.to, "gone"));
        match lines
            .iter_mut()
            .find(|(measure, _)| *measure == &*cause.measure)
        {
            Some((_, line)) => {
                line.push_str(", ");
                line.push_str(&part);
            }
            None => lines.push((&cause.measure, part)),
        }
    }
    lines
        .into_iter()
        .map(|(measure, parts)| format!("{measure}: {parts}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use measures::built_in::Measures;
    use measures::{FunctionValue, Reading};

    fn measures() -> BTreeMap<String, Measure> {
        let measure = |command: &'static str, warn, fail| Measure {
            about: String::new(),
            command: Command::BuiltIn(command),
            paths: Vec::new(),
            ignore: Vec::new(),
            warn,
            fail,
        };
        BTreeMap::from([
            ("file_lines".to_string(), measure("file-lines", 500, 1000)),
            (
                "locator".to_string(),
                Measure {
                    command: Command::Script("grep -c Locator || true".to_string()),
                    ..measure("file-lines", 0, 10)
                },
            ),
            (
                "function_lines".to_string(),
                measure("function-lines", 40, 80),
            ),
        ])
    }

    /// A version at `commit` with `functions` as (name, lines), scored
    /// `score`, or deleted where `file_lines` is `None`.
    fn version(
        commit: usize,
        score: Option<f64>,
        file_lines: Option<usize>,
        functions: &[(Option<&str>, usize)],
    ) -> Version {
        let functions = functions
            .iter()
            .enumerate()
            .map(|(i, &(name, value))| FunctionValue {
                name: name.map(str::to_string),
                lines: i + 1..=i + 1,
                value,
            })
            .collect();
        Version {
            commit,
            measures: file_lines.map(|lines| Measures {
                lines,
                complexity: 0,
                longest_function: None,
                nesting: None,
            }),
            health: file_lines.map(|lines| {
                Rc::new(Health {
                    score,
                    readings: vec![
                        Reading {
                            measure: "file_lines".into(),
                            values: Values::File(lines),
                        },
                        Reading {
                            measure: "function_lines".into(),
                            values: Values::Functions(functions),
                        },
                    ],
                    errors: Vec::new(),
                })
            }),
        }
    }

    fn trends_of(versions: Vec<(&str, Vec<Version>)>, first_in_window: usize) -> Vec<Trend> {
        let versions = versions
            .into_iter()
            .map(|(path, versions)| (PathBuf::from(path), versions))
            .collect();
        trends(&versions, first_in_window, &measures())
    }

    #[test]
    fn a_trend_runs_from_the_start_of_the_window_to_now() {
        let trends = trends_of(
            vec![(
                "a.rs",
                vec![
                    version(0, Some(9.9), Some(100), &[(Some("gather"), 40)]),
                    version(1, Some(9.0), Some(100), &[(Some("gather"), 60)]),
                    version(3, Some(7.0), Some(100), &[(Some("gather"), 80)]),
                    version(4, Some(6.0), Some(600), &[(Some("gather"), 70), (None, 60)]),
                ],
            )],
            2,
        );

        assert_eq!(trends.len(), 1);
        let trend = &trends[0];
        assert_eq!((trend.from, trend.to, trend.commits), (9.0, 6.0, 2));
        assert_eq!(trend.change(), -3.0);
        assert_eq!(
            describe(&trend.causes, true),
            [
                "function_lines: (line 2) new → 60, gather 60 → 70",
                "file_lines: 100 → 600"
            ]
        );
    }

    #[test]
    fn unscored_ends_give_way_to_the_nearest_scored_versions() {
        let trends = trends_of(
            vec![(
                "a.rs",
                vec![
                    version(0, Some(9.0), Some(100), &[]),
                    version(1, None, Some(100), &[]),
                    version(2, Some(8.0), Some(100), &[]),
                    version(3, None, Some(100), &[]),
                ],
            )],
            2,
        );

        assert_eq!((trends[0].from, trends[0].to), (9.0, 8.0));
    }

    #[test]
    fn a_file_added_in_the_window_starts_from_its_first_version() {
        let trends = trends_of(
            vec![(
                "a.rs",
                vec![
                    version(3, Some(10.0), Some(100), &[]),
                    version(4, Some(8.5), Some(100), &[]),
                ],
            )],
            2,
        );

        assert_eq!(
            (trends[0].from, trends[0].to, trends[0].commits),
            (10.0, 8.5, 2)
        );
    }

    #[test]
    fn files_gone_unchanged_or_not_code_have_no_trend() {
        let trends = trends_of(
            vec![
                (
                    "deleted.rs",
                    vec![
                        version(0, Some(9.0), Some(100), &[]),
                        version(3, None, None, &[]),
                    ],
                ),
                ("unchanged.rs", vec![version(0, Some(9.0), Some(100), &[])]),
                (
                    "README.md",
                    vec![
                        version(0, Some(9.0), Some(100), &[]),
                        version(3, Some(5.0), Some(900), &[]),
                    ],
                ),
            ],
            2,
        );

        assert!(trends.is_empty());
    }

    #[test]
    fn files_a_plugin_measures_are_listed_without_a_known_language() {
        let with_locator = |commit, score, uses| {
            let mut version = version(commit, Some(score), Some(100), &[]);
            let mut health = (**version.health.as_ref().unwrap()).clone();
            health.readings = vec![Reading {
                measure: "locator".into(),
                values: Values::File(uses),
            }];
            version.health = Some(Rc::new(health));
            version
        };
        let trends = trends_of(
            vec![
                (
                    "Service.cs",
                    vec![with_locator(0, 10.0, 0), with_locator(3, 8.0, 5)],
                ),
                (
                    "Other.cs",
                    vec![
                        version(0, Some(10.0), Some(100), &[]),
                        version(3, Some(8.0), Some(800), &[]),
                    ],
                ),
            ],
            2,
        );

        assert_eq!(trends.len(), 1);
        assert_eq!(trends[0].path, Path::new("Service.cs"));
        assert_eq!(describe(&trends[0].causes, true), ["locator: 0 → 5"]);
    }

    #[test]
    fn an_unnamed_function_that_moved_pairs_with_itself() {
        let trends = trends_of(
            vec![(
                "a.test.ts",
                vec![
                    version(0, Some(9.0), Some(100), &[(None, 50)]),
                    version(3, Some(8.0), Some(100), &[(Some("setup"), 10), (None, 60)]),
                ],
            )],
            2,
        );

        assert_eq!(
            describe(&trends[0].causes, true),
            ["function_lines: (line 2) 50 → 60"]
        );
    }

    #[test]
    fn over_limits_lists_what_costs_points_now() {
        let version = version(
            0,
            Some(5.0),
            Some(750),
            &[(Some("small"), 40), (Some("gather"), 100), (None, 60)],
        );
        let causes = over_limits(version.health.as_ref().unwrap(), &measures());

        assert_eq!(
            describe(&causes, false),
            ["function_lines: gather 100, (line 3) 60", "file_lines: 750"]
        );
    }
}
