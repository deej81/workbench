use std::collections::{BTreeMap, HashMap};
use std::io;
use std::ops::RangeInclusive;
use std::path::Path;
use std::rc::Rc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::config::{self, Command, Measure};
use crate::files::{self, Function};
use crate::plugins::{self, Runner};

/// The most a file's score loses for each value at `fail`, from 10.
const COST_AT_FAIL: f64 = 2.0;
pub const BEST_SCORE: f64 = 10.0;
const WORST_SCORE: f64 = 1.0;

/// A repo's `[[measure]]` entries, ready to apply to file versions.
pub struct Engine {
    measures: Vec<Applied>,
    /// `None` without plugin measures, so a repo using only built-ins needs
    /// nowhere to record trust, like a CI container without a home.
    runner: Option<Runner>,
}

struct Applied {
    name: Rc<str>,
    measure: Measure,
    /// `None` for every file.
    paths: Option<Gitignore>,
    /// `None` to skip none.
    ignore: Option<Gitignore>,
}

/// A file version's values for each measure applying to it, and its score.
#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    /// `None` where a repo's own measure failed. Scoring without it would
    /// treat the version as if the measure found nothing.
    pub score: Option<f64>,
    pub readings: Vec<Reading>,
    pub errors: Vec<PluginError>,
}

/// A repo's own measure that failed on a file version.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginError {
    pub measure: Rc<str>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub measure: Rc<str>,
    pub values: Values,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    File(usize),
    Functions(Vec<FunctionValue>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionValue {
    pub name: Option<String>,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    pub value: usize,
}

impl Engine {
    /// Says which plugin measures it skips as untrusted, so skipping is never
    /// silent.
    pub fn open(root: &Path) -> io::Result<Self> {
        let measures = config::measures(root)?;
        let has_plugins = measures
            .values()
            .any(|measure| matches!(measure.command, Command::Script(_)));
        if !has_plugins {
            return Engine::with_runner(root, measures, None);
        }
        let untrusted = plugins::Trust::load()?.untrusted(root, &measures)?;
        if !untrusted.is_empty() {
            eprint!("{}", plugins::untrusted_notice(&untrusted));
        }
        Engine::with_runner(root, measures, Some(Runner::new(root)?))
    }

    fn with_runner(
        root: &Path,
        measures: BTreeMap<String, Measure>,
        runner: Option<Runner>,
    ) -> io::Result<Self> {
        let measures = measures
            .into_iter()
            .map(|(name, measure)| {
                Ok(Applied {
                    paths: patterns(root, &name, &measure.paths)?,
                    ignore: patterns(root, &name, &measure.ignore)?,
                    name: name.into(),
                    measure,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Engine { measures, runner })
    }

    pub fn measure(&self, name: &str) -> Option<&Measure> {
        self.measures
            .iter()
            .find(|applied| &*applied.name == name)
            .map(|applied| &applied.measure)
    }

    /// A file version's measures and health, both from one parse, or `None`
    /// where it's binary.
    pub fn measure_file(&self, path: &Path, bytes: &[u8]) -> Option<(files::Measures, Health)> {
        let functions = files::functions(path, bytes);
        let measures = files::measure_with(bytes, functions.as_deref())?;
        let health = self.evaluate(path, bytes, &measures, functions.as_deref());
        Some((measures, health))
    }

    fn evaluate(
        &self,
        path: &Path,
        bytes: &[u8],
        measures: &files::Measures,
        functions: Option<&[Function]>,
    ) -> Health {
        let mut readings = Vec::new();
        let mut errors = Vec::new();
        for applied in self.measures.iter().filter(|applied| applied.applies(path)) {
            let values = match &applied.measure.command {
                Command::BuiltIn(built_in) => built_in_values(built_in, measures, functions),
                // Recorded rather than returned, so one bad output in an old
                // version doesn't stop every other file being measured.
                Command::Script(command) => self
                    .runner
                    .as_ref()
                    .expect("an engine with plugin measures has a runner")
                    .run(&applied.name, command, path, bytes)
                    .unwrap_or_else(|err| {
                        errors.push(PluginError {
                            measure: applied.name.clone(),
                            message: err.to_string(),
                        });
                        None
                    })
                    .map(Values::File),
            };
            readings.extend(values.map(|values| Reading {
                measure: applied.name.clone(),
                values,
            }));
        }
        Health {
            score: errors.is_empty().then(|| self.score(&readings)),
            readings,
            errors,
        }
    }

    pub fn score(&self, readings: &[Reading]) -> f64 {
        let cost: f64 = readings
            .iter()
            .filter_map(|reading| {
                let measure = self.measure(&reading.measure)?;
                Some(match &reading.values {
                    Values::File(value) => cost(measure, *value),
                    Values::Functions(functions) => functions
                        .iter()
                        .map(|function| cost(measure, function.value))
                        .sum(),
                })
            })
            .sum();
        (BEST_SCORE - cost).max(WORST_SCORE)
    }
}

impl Applied {
    fn applies(&self, path: &Path) -> bool {
        let matches = |patterns: &Gitignore| {
            patterns
                .matched_path_or_any_parents(path, false)
                .is_ignore()
        };
        self.paths.as_ref().is_none_or(matches) && !self.ignore.as_ref().is_some_and(matches)
    }
}

fn patterns(root: &Path, name: &str, patterns: &[String]) -> io::Result<Option<Gitignore>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GitignoreBuilder::new(root);
    for pattern in patterns {
        builder.add_line(None, pattern).map_err(|err| {
            config::in_file(format!(
                "[[measure]] {name} invalid pattern {pattern:?}: {err}"
            ))
        })?;
    }
    builder.build().map(Some).map_err(config::in_file)
}

/// `None` where the measure doesn't apply, like function length in a
/// language without a parser.
fn built_in_values(
    built_in: &str,
    measures: &files::Measures,
    functions: Option<&[Function]>,
) -> Option<Values> {
    let per_function = |value: fn(&Function) -> Option<usize>| {
        Values::Functions(
            functions
                .unwrap_or_default()
                .iter()
                .filter_map(|function| {
                    Some(FunctionValue {
                        name: function.name.clone(),
                        lines: function.lines.clone(),
                        value: value(function)?,
                    })
                })
                .collect(),
        )
    };
    match built_in {
        "file-lines" => Some(Values::File(measures.lines)),
        _ if functions.is_none() => None,
        // Data, like a table of translations, is long without being hard to read.
        "function-lines" => Some(per_function(|f| (!f.mostly_values).then_some(f.own_lines))),
        "nesting-depth" => Some(per_function(|f| Some(f.nesting))),
        _ => unreachable!("config only accepts built-in measures workbench has"),
    }
}

/// A built-in measure of one file, as `workbench measure` prints it. `None`
/// where it doesn't apply, like to a binary file.
pub fn built_in(name: &str, path: &Path, bytes: &[u8]) -> Option<Values> {
    let functions = files::functions(path, bytes);
    let measures = files::measure_with(bytes, functions.as_deref())?;
    built_in_values(name, &measures, functions.as_deref())
}

/// A value's cost to its file's score: none up to `warn`, then `COST_AT_FAIL`
/// for each span from `warn` to `fail` past it.
pub fn cost(measure: &Measure, value: usize) -> f64 {
    if value <= measure.warn {
        return 0.0;
    }
    let span = (measure.fail - measure.warn).max(1);
    COST_AT_FAIL * (value - measure.warn) as f64 / span as f64
}

/// Functions by name and which of the functions with that name it is, so
/// clauses sharing a name, or closures without one, still pair up in order.
pub fn by_name(functions: &[FunctionValue]) -> HashMap<(Option<&str>, usize), &FunctionValue> {
    let mut seen: HashMap<Option<&str>, usize> = HashMap::new();
    functions
        .iter()
        .map(|function| {
            let name = function.name.as_deref();
            let nth = seen.entry(name).or_default();
            *nth += 1;
            ((name, *nth), function)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn engine(name: &str, config: Option<&str>) -> Engine {
        let dir = std::env::temp_dir().join(format!("workbench-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        if let Some(config) = config {
            fs::write(dir.join(".workbench/config.toml"), config).unwrap();
        }
        let engine = Engine::open(&dir);
        fs::remove_dir_all(&dir).unwrap();
        engine.unwrap()
    }

    fn evaluate(engine: &Engine, path: &str, source: &str) -> Health {
        engine
            .measure_file(Path::new(path), source.as_bytes())
            .unwrap()
            .1
    }

    fn function_lines(values: &[usize]) -> Vec<Reading> {
        let functions = values
            .iter()
            .map(|&value| FunctionValue {
                name: None,
                lines: 1..=value,
                value,
            })
            .collect();
        vec![Reading {
            measure: "function_lines".into(),
            values: Values::Functions(functions),
        }]
    }

    #[test]
    fn each_value_over_warn_costs_two_points_per_span_to_fail() {
        let engine = engine("health-score", None);
        let score = |values: &[usize]| engine.score(&function_lines(values));
        let rounded = |values: &[usize]| (score(values) * 10.0).round() / 10.0;
        assert_eq!(score(&[40, 12]), 10.0);
        assert_eq!(rounded(&[82]), 7.9);
        assert_eq!(rounded(&[124]), 5.8);
        assert_eq!(rounded(&[106]), 6.7);
        assert_eq!(score(&[70, 68, 61, 60, 53, 47, 46]), 3.75);
        assert_eq!(score(&[400]), 1.0);
    }

    #[test]
    fn warn_equal_to_fail_counts_as_a_span_of_one() {
        let config = r#"
            [[measure]]
            name = "function_lines"
            about = "a"
            command = "workbench measure function-lines"
            warn = 30
            fail = 30
        "#;
        let engine = engine("health-span", Some(config));
        assert_eq!(engine.score(&function_lines(&[31])), 8.0);
    }

    #[test]
    fn measures_apply_to_their_paths_and_languages() {
        let config = r#"
            [[measure]]
            name = "file_lines"
            about = "a"
            command = "workbench measure file-lines"
            warn = 1
            fail = 3

            [[measure]]
            name = "function_lines"
            about = "a"
            command = "workbench measure function-lines"
            paths = ["src/"]
            ignore = ["src/generated/"]
            warn = 1
            fail = 2
        "#;
        let engine = engine("health-paths", Some(config));
        let source = "fn a() {\n    b();\n}\n";
        let measured = |path| {
            evaluate(&engine, path, source)
                .readings
                .into_iter()
                .map(|reading| reading.measure.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(measured("src/a/b.rs"), ["file_lines", "function_lines"]);
        assert_eq!(measured("lib/a.rs"), ["file_lines"]);
        assert_eq!(measured("src/generated/a.rs"), ["file_lines"]);
        assert_eq!(measured("src/a.md"), ["file_lines"]);

        let health = evaluate(&engine, "src/a.rs", source);
        // 3 lines is at fail for the file and two spans past warn for the function.
        assert_eq!(health.score, Some(4.0));
        assert_eq!(
            health.readings[1].values,
            Values::Functions(vec![FunctionValue {
                name: Some("a".to_string()),
                lines: 1..=3,
                value: 3,
            }])
        );
    }

    #[test]
    fn functions_mostly_of_values_have_no_length() {
        let engine = engine("health-values", None);
        let locale = r#"const error = () => {
  const Sizable = {
    string: { unit: "characters", verb: "to have" },
    file: { unit: "bytes", verb: "to have" },
  };
  return Sizable;
};
"#;
        let health = evaluate(&engine, "en.ts", locale);
        let lengths = health
            .readings
            .iter()
            .find(|reading| &*reading.measure == "function_lines")
            .map(|reading| &reading.values);
        assert_eq!(lengths, Some(&Values::Functions(Vec::new())));
    }

    /// An engine with a plugin that prints something other than a number,
    /// trusted in its own trust file, or not.
    fn plugin_engine(name: &str, trusted: bool) -> Engine {
        let config = r#"
            [[measure]]
            name = "locators"
            about = "a"
            command = "echo many"
            warn = 0
            fail = 5

            [[measure]]
            name = "file_lines"
            about = "a"
            command = "workbench measure file-lines"
            warn = 0
            fail = 1
        "#;
        let dir = std::env::temp_dir().join(format!("workbench-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        fs::write(dir.join(".workbench/config.toml"), config).unwrap();
        let measures = config::measures(&dir).unwrap();
        let mut trust = plugins::Trust::load_from(dir.join(".state/trusted")).unwrap();
        if trusted {
            trust.trust(&dir, &measures).unwrap();
        }
        let runner = Runner::open(&dir, trust).unwrap();
        Engine::with_runner(&dir, measures, Some(runner)).unwrap()
    }

    fn file_lines() -> [Reading; 1] {
        [Reading {
            measure: "file_lines".into(),
            values: Values::File(1),
        }]
    }

    #[test]
    fn an_untrusted_plugin_is_skipped() {
        let health = evaluate(&plugin_engine("health-untrusted", false), "a.cs", "a\n");
        assert_eq!(health.score, Some(8.0));
        assert_eq!(health.readings, file_lines());
        assert!(health.errors.is_empty());
    }

    #[test]
    fn a_failed_plugin_leaves_the_version_unscored() {
        let health = evaluate(&plugin_engine("health-failed", true), "a.cs", "a\n");
        assert_eq!(health.score, None);
        assert_eq!(health.readings, file_lines());
        assert_eq!(health.errors.len(), 1);
        assert!(
            health.errors[0]
                .message
                .starts_with("measure locators on a.cs:"),
            "{}",
            health.errors[0].message
        );
    }
}
