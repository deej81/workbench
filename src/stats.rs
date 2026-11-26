use std::path::PathBuf;

use crate::language;

pub struct Summary {
    pub files: usize,
    pub median: f64,
    pub mean: f64,
    pub max: usize,
}

impl Summary {
    pub fn new(mut lengths: Vec<usize>) -> Option<Self> {
        if lengths.is_empty() {
            return None;
        }
        lengths.sort_unstable_by(|a, b| b.cmp(a));
        Some(Summary {
            files: lengths.len(),
            median: median(&lengths),
            mean: mean(&lengths),
            max: lengths[0],
        })
    }
}

/// One entry per language in `language::ALL`, `None` where the language has no files.
pub fn by_language(files: &[(PathBuf, usize)]) -> Vec<Option<Summary>> {
    language::ALL
        .iter()
        .map(|lang| {
            let lengths = files
                .iter()
                .filter(|(path, _)| {
                    language::for_path(path).is_some_and(|l| l.name() == lang.name())
                })
                .map(|(_, len)| *len)
                .collect();
            Summary::new(lengths)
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
