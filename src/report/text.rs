use std::fmt::Write as _;
use std::path::Path;

use super::{format_value, FileReport, Report, CHANGE_WINDOW_DAYS};
use crate::dupes::{self, Group};
use crate::stats::Summary;

type Metric = fn(&Summary) -> f64;

// Enough to see the pattern and where to start; the HTML report lists them all.
const MAX_FILES_PER_GROUP: usize = 5;

/// The report as compact plain text, for agents to read in few tokens.
pub fn report(report: &Report) -> String {
    let mut text = format!("# {}\n", report.name);
    if let (Some(first), Some(last)) = (report.commits.first(), report.commits.last()) {
        let _ = writeln!(
            text,
            "{} commits, {} to {}",
            report.commits.len(),
            first.date,
            last.date
        );
    }

    let metrics: [(&str, Metric); 7] = [
        ("files", |s| s.files as f64),
        ("median lines", |s| s.lines.median),
        ("mean lines", |s| s.lines.mean),
        ("max lines", |s| s.lines.max as f64),
        ("median complexity", |s| s.complexity.median),
        ("mean complexity", |s| s.complexity.mean),
        ("max complexity", |s| s.complexity.max as f64),
    ];
    // Language sections repeat many of the overall top entries. The HTML shows
    // them again so each section stands alone, but here they only cost tokens.
    let (shown_paths, shown_groups): (Vec<&Path>, Vec<u64>) =
        report
            .sections
            .first()
            .map_or_else(Default::default, |all| {
                (
                    all.hotspots.iter().map(|h| h.path.as_path()).collect(),
                    all.dupes.iter().map(|g| g.fingerprint).collect(),
                )
            });
    for (i, section) in report.sections.iter().enumerate() {
        let repeat = |seen: bool| i == 0 || !seen;
        let hotspots: Vec<_> = section
            .hotspots
            .iter()
            .filter(|h| repeat(shown_paths.contains(&h.path.as_path())))
            .collect();
        let groups: Vec<_> = section
            .dupes
            .iter()
            .filter(|g| repeat(shown_groups.contains(&g.fingerprint)))
            .collect();
        let _ = writeln!(text, "\n## {}", section.name);
        let first = section.points.iter().flatten().next();
        let now = section.points.last().and_then(Option::as_ref);
        for (label, metric) in metrics {
            let value =
                |s: Option<&Summary>| s.map_or("0".to_string(), |s| format_value(metric(s)));
            let _ = writeln!(text, "{label:<18}{} → {}", value(first), value(now));
        }
        if !hotspots.is_empty() {
            let _ = writeln!(
                text,
                "\n### Hotspots: complexity × changes in the last {CHANGE_WINDOW_DAYS} days\n  score  complexity  changes  path"
            );
            for hotspot in hotspots {
                let _ = writeln!(
                    text,
                    "{:>7}{:>12}{:>9}  {}",
                    hotspot.score(),
                    hotspot.complexity,
                    hotspot.changes,
                    hotspot.path.display()
                );
            }
            if section.hotspot_count > section.hotspots.len() {
                let _ = writeln!(
                    text,
                    "{} of {} hotspots",
                    section.hotspots.len(),
                    section.hotspot_count
                );
            }
        }
        let groups_cut = (section.group_count > section.dupes.len()).then(|| {
            format!(
                "{} of {} groups, {} duplicated lines; workbench dupes lists all",
                section.dupes.len(),
                section.group_count,
                section.duplicated_lines
            )
        });
        dupes(&mut text, groups, groups_cut);
    }
    if report.sections.len() > 1 {
        text.push_str("\nLanguage sections omit entries already listed under All files.\n");
    }
    text
}

/// What the report knows about one file, in the same style as `report`.
pub fn file(report: &Report, file: &FileReport) -> String {
    let mut text = format!("# {}\n", file.path.display());
    if let Some(language) = file.language {
        let _ = writeln!(text, "language    {language}");
    }
    let _ = writeln!(text, "lines       {}", file.measures.lines);
    let _ = writeln!(text, "complexity  {}", file.measures.complexity);
    let _ = writeln!(
        text,
        "changes     {} in the last {CHANGE_WINDOW_DAYS} days, since any rewrite",
        file.changes
    );
    if let Some(rank) = file.rank {
        let _ = writeln!(
            text,
            "hotspot     #{rank} of {}, score {}",
            report.hotspots.len(),
            file.score()
        );
    }
    if let Some(first) = file.versions.first() {
        let _ = writeln!(
            text,
            "history     {} lines on {} → {} now, peak {}, {} versions",
            first.measures.map_or(0, |m| m.lines),
            report.commits[first.commit].date,
            file.measures.lines,
            file.peak(),
            file.versions
                .iter()
                .filter(|v| v.measures.is_some())
                .count()
        );
    } else {
        text.push_str("history     not committed yet\n");
    }
    dupes(&mut text, file.dupes.iter().copied(), None);
    text
}

/// `cut` says how many groups were left out, if any were.
fn dupes<'a>(text: &mut String, groups: impl IntoIterator<Item = &'a Group>, cut: Option<String>) {
    let mut groups = groups.into_iter().peekable();
    if groups.peek().is_none() {
        return;
    }
    text.push_str("\n### Duplicated code: lines × copies\n");
    for group in groups {
        // Copies in the same file share one path, which is where most of the
        // tokens go in big groups.
        let mut ranges: Vec<(&Path, Vec<String>)> = Vec::new();
        for copy in &group.copies {
            let range = format!("{}-{}", copy.lines.start(), copy.lines.end());
            match ranges.iter_mut().find(|(path, _)| *path == copy.path) {
                Some((_, file_ranges)) => file_ranges.push(range),
                None => ranges.push((&copy.path, vec![range])),
            }
        }
        let mut files: Vec<String> = ranges
            .iter()
            .take(MAX_FILES_PER_GROUP)
            .map(|(path, file_ranges)| format!("{}:{}", path.display(), file_ranges.join(",")))
            .collect();
        if ranges.len() > MAX_FILES_PER_GROUP {
            files.push(format!(
                "+{} more files",
                ranges.len() - MAX_FILES_PER_GROUP
            ));
        }
        let _ = writeln!(
            text,
            "- {} × {}: {}",
            group.lines(),
            group.copies.len(),
            files.join(", ")
        );
        let _ = writeln!(
            text,
            "  {}",
            dupes::describe_differences(&group.differences)
        );
    }
    if let Some(cut) = cut {
        let _ = writeln!(text, "{cut}");
    }
}
