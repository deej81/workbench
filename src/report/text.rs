use std::fmt::Write as _;
use std::path::Path;

use super::{format_value, FileReport, PluginFailure, Report, SHOWN_PLUGIN_ERRORS, TOP_FINDINGS};
use crate::dupes::{self, Group};
use crate::layout;
use crate::stats::Summary;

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

    text.push_str("\n## Metrics\n");
    for section in &report.sections {
        let _ = writeln!(text, "\n### {}", section.name);
        let first = section.points.iter().flatten().next();
        let now = section.points.last().and_then(Option::as_ref);
        for metric in section.metrics() {
            let value = |s: Option<&Summary>| {
                s.and_then(metric.value)
                    .map_or("0".to_string(), format_value)
            };
            let label = metric.text_label;
            let _ = writeln!(text, "{label:<18}{} → {}", value(first), value(now));
        }
    }

    text.push_str("\n## Findings\n");
    let hotspots: Vec<_> = report.code_hotspots().collect();
    if !hotspots.is_empty() {
        let _ = writeln!(
            text,
            "\n### Hotspots: complexity × changes in the last {} days, for files changed at least {} times\n  score  complexity  changes  path",
            report.hotspot_config.window_days,
            report.hotspot_config.min_changes
        );
        for hotspot in hotspots.iter().take(TOP_FINDINGS) {
            let _ = writeln!(
                text,
                "{:>7}{:>12}{:>9}  {}",
                hotspot.score(),
                hotspot.complexity,
                hotspot.changes,
                hotspot.path.display()
            );
        }
        if hotspots.len() > TOP_FINDINGS {
            let _ = writeln!(text, "{TOP_FINDINGS} of {} hotspots", hotspots.len());
        }
    }
    let groups_cut = (report.groups.len() > TOP_FINDINGS).then(|| {
        format!(
            "{TOP_FINDINGS} of {} groups, {} duplicated lines; workbench dupes lists all",
            report.groups.len(),
            report.duplicated_lines()
        )
    });
    dupes(
        &mut text,
        report.groups.iter().take(TOP_FINDINGS),
        groups_cut,
    );
    if report.layout.iter().any(layout::Group::has_findings) {
        text.push_str("\n### Layout: siblings laid out differently\n");
        layout(&mut text, &report.layout);
    }
    plugin_errors(&mut text, &report.plugin_errors());
    text
}

/// Each sibling group with something laid out differently, and what it is.
pub fn layout(text: &mut String, groups: &[layout::Group]) {
    for group in groups.iter().filter(|g| g.has_findings()) {
        let _ = writeln!(
            text,
            "{} ({} roles shared by all)",
            group.siblings.join(", "),
            group.shared_roles
        );
        for gap in &group.gaps {
            let _ = writeln!(
                text,
                "- {}  missing for {}, like {}",
                gap.role,
                gap.missing.join(", "),
                gap.example.display()
            );
        }
        for scattered in &group.scattered {
            let places: Vec<String> = scattered
                .places
                .iter()
                .map(|(role, siblings)| format!("{role} for {}", siblings.join(", ")))
                .collect();
            let _ = writeln!(
                text,
                "- {} in a different place per sibling: {}",
                scattered.kind,
                places.join("; ")
            );
        }
    }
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
        "changes     {} in the last {} days, since any rewrite",
        file.changes, report.hotspot_config.window_days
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
    plugin_errors(
        &mut text,
        &report
            .plugin_errors_in(file.path, file.versions)
            .collect::<Vec<_>>(),
    );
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

/// How many versions went unscored because a repo's own measure failed, and
/// the first few, so a broken measure can be fixed.
fn plugin_errors(text: &mut String, failures: &[PluginFailure]) {
    if failures.is_empty() {
        return;
    }
    let plural = if failures.len() == 1 { "" } else { "s" };
    let _ = writeln!(text, "\n## {} plugin error{plural}", failures.len());
    for failure in failures.iter().take(SHOWN_PLUGIN_ERRORS) {
        let _ = writeln!(
            text,
            "- {} on {} at {} ({}): {}",
            failure.error.measure,
            failure.path.display(),
            &failure.commit.id[..7],
            failure.commit.date,
            failure.error.message
        );
    }
    if failures.len() > SHOWN_PLUGIN_ERRORS {
        let _ = writeln!(text, "+{} more", failures.len() - SHOWN_PLUGIN_ERRORS);
    }
}
