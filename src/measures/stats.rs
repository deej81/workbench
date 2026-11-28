use std::path::PathBuf;

use super::built_in::Measures;
use crate::language;

pub struct Summary {
    pub files: usize,
    pub lines: Stats,
    pub complexity: Stats,
    /// `None` where no file has a parser.
    pub longest_function: Option<usize>,
}

pub struct Stats {
    pub median: f64,
    pub mean: f64,
    pub max: usize,
}

impl Summary {
    pub fn new(measures: &[Measures]) -> Option<Self> {
        if measures.is_empty() {
            return None;
        }
        Some(Summary {
            files: measures.len(),
            lines: Stats::new(measures.iter().map(|m| m.lines).collect()),
            complexity: Stats::new(measures.iter().map(|m| m.complexity).collect()),
            longest_function: measures.iter().filter_map(|m| m.longest_function).max(),
        })
    }
}

impl Stats {
    /// Expects at least one value.
    fn new(mut values: Vec<usize>) -> Self {
        values.sort_unstable_by(|a, b| b.cmp(a));
        Stats {
            median: median(&values),
            mean: mean(&values),
            max: values[0],
        }
    }
}

/// One entry per language in `language::ALL`, `None` where the language has no files.
pub fn by_language(files: &[(PathBuf, Measures)]) -> Vec<Option<Summary>> {
    language::ALL
        .iter()
        .map(|lang| {
            let measures: Vec<Measures> = files
                .iter()
                .filter(|(path, _)| {
                    language::for_path(path).is_some_and(|l| l.name() == lang.name())
                })
                .map(|(_, measures)| *measures)
                .collect();
            Summary::new(&measures)
        })
        .collect()
}

/// Expects `sorted` in descending order.
fn median(sorted: &[usize]) -> f64 {
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) as f64 / 2.0
    } else {
        sorted[mid] as f64
    }
}

fn mean(values: &[usize]) -> f64 {
    values.iter().sum::<usize>() as f64 / values.len() as f64
}
