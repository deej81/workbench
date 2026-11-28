use std::fmt::Write as _;
use std::path::Path;

use super::{
    format_score, format_value, scores, FileReport, PluginFailure, Report, SHOWN_PLUGIN_ERRORS,
    TOP_FINDINGS,
};
use crate::measures::stats::Summary;
use crate::tools::coupling;
use crate::tools::dupes::{self, Group, Namesakes};
use crate::tools::layout;
use crate::tools::reviewed::Review;

// Enough to see the pattern and where to start; the HTML report lists them all.
const MAX_FILES_PER_GROUP: usize = 5;
// Enough to see which way a file is going; the HTML report charts them all.
const TREND_SCORES: usize = 8;
/// What the numbers in each line `coupling` writes are.
pub const COUPLING_KEY: &str = "(commits together, and their share of the less-changed side's; a directory stands for the files listed with it, each with its commits together)";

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

    metrics(&mut text, report);
    text.push_str("\n## Findings\n");
    hotspots(&mut text, report);
    getting_worse(&mut text, report);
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
    namesakes(&mut text, &report.namesakes);
    if !report.groups.is_empty() || !report.namesakes.is_empty() {
        let _ = writeln!(text, "\n{}", dupes::SCOPE);
    }
    if report.layout.iter().any(layout::Group::has_findings) {
        text.push_str("\n### Layout: siblings laid out differently\n");
        layout(&mut text, &report.layout);
    }
    coupling_section(&mut text, report);
    plugin_errors(&mut text, &report.plugin_errors());
    text
}

fn metrics(text: &mut String, report: &Report) {
    // The commit count shows when the window is too thin to show a trend, as in
    // a slow-moving repo, which can widen it with `window_days`.
    let in_window = report.commits.len() - report.first_in_window;
    let plural = if in_window == 1 { "" } else { "s" };
    let _ = writeln!(
        text,
        "\n## Metrics (last {} days, {in_window} commit{plural})",
        report.hotspot_config.window_days
    );
    // Starting from the state the commit before the window left, as the first
    // commit says more about a repo's early prototypes than where it's heading.
    let start = report.first_in_window.saturating_sub(1);
    for section in &report.sections {
        let points = &section.points[start..];
        if points.iter().all(Option::is_none) {
            continue;
        }
        let _ = writeln!(text, "\n### {}", section.name);
        let first = points.iter().flatten().next();
        let now = points.last().and_then(Option::as_ref);
        for metric in section.metrics() {
            let value = |s: Option<&Summary>| {
                s.and_then(metric.value)
                    .map_or("0".to_string(), format_value)
            };
            let label = metric.text_label;
            let _ = writeln!(text, "{label:<18}{} → {}", value(first), value(now));
        }
        if let Some((first, now)) = ends(&section.scores[start..]) {
            let now = now.map_or("unscored".to_string(), format_score);
            let _ = writeln!(text, "{:<18}{} → {now}", "score", format_score(first));
        }
        for (measure, totals) in &section.totals {
            if let Some((first, now)) = ends(&totals[start..]) {
                let now = now.map_or("unknown".to_string(), |n| n.to_string());
                let _ = writeln!(text, "{measure:<18}{first} → {now}");
            }
        }
    }
}

fn hotspots(text: &mut String, report: &Report) {
    let hotspots: Vec<_> = report.listed_hotspots().collect();
    if !hotspots.is_empty() {
        let _ = writeln!(
            text,
            "\n### Hotspots: changes × points lost in the last {} days, for files changed at least {} times\n  score  health  changes  path",
            report.hotspot_config.window_days,
            report.hotspot_config.min_changes
        );
        for hotspot in hotspots.iter().take(TOP_FINDINGS) {
            let _ = writeln!(
                text,
                "{:>7}{:>8}{:>9}  {}",
                format_score(hotspot.score()),
                format_score(hotspot.health),
                hotspot.changes,
                hotspot.path.display()
            );
            for line in scores::describe(&hotspot.causes, false) {
                let _ = writeln!(text, "{:26}{line}", "");
            }
        }
        if hotspots.len() > TOP_FINDINGS {
            let _ = writeln!(text, "{TOP_FINDINGS} of {} hotspots", hotspots.len());
        }
    }
}

fn getting_worse(text: &mut String, report: &Report) {
    if !report.getting_worse.is_empty() {
        let _ = writeln!(
            text,
            "\n### Getting worse (last {} days)",
            report.hotspot_config.window_days
        );
        for trend in report.getting_worse.iter().take(TOP_FINDINGS) {
            let plural = if trend.commits == 1 { "" } else { "s" };
            let _ = writeln!(
                text,
                "{:>6}  {}  {} → {}  in {} commit{plural}",
                format!("{:.1}", trend.change()),
                trend.path.display(),
                format_score(trend.from),
                format_score(trend.to),
                trend.commits
            );
            for line in scores::describe(&trend.causes, true) {
                let _ = writeln!(text, "{:8}{line}", "");
            }
        }
        if report.getting_worse.len() > TOP_FINDINGS {
            let _ = writeln!(
                text,
                "{TOP_FINDINGS} of {} files getting worse",
                report.getting_worse.len()
            );
        }
    }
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
                "- {}  missing for {}, like {}  {}",
                gap.role,
                gap.missing.join(", "),
                gap.example.display(),
                gap.review.id()
            );
            previously(text, &gap.review);
        }
        for scattered in &group.scattered {
            let places: Vec<String> = scattered
                .places
                .iter()
                .map(|(role, siblings)| format!("{role} for {}", siblings.join(", ")))
                .collect();
            let _ = writeln!(
                text,
                "- {} in a different place per sibling: {}  {}",
                scattered.kind,
                places.join("; "),
                scattered.review.id()
            );
            previously(text, &scattered.review);
        }
    }
}

fn coupling_section(text: &mut String, report: &Report) {
    if report.coupling.is_empty() {
        return;
    }
    let days = report.hotspot_config.window_days;
    let _ = writeln!(
        text,
        "\n### Coupling: files apart that changed together in the last {days} days\n{COUPLING_KEY}"
    );
    let shown = report.coupling.len().min(TOP_FINDINGS);
    coupling(text, &report.coupling[..shown]);
    if report.coupling.len() > shown {
        let _ = writeln!(
            text,
            "{shown} of {} pairs; workbench coupling lists all",
            report.coupling.len()
        );
    }
}

/// Each pair of places apart that keep changing together.
pub fn coupling(text: &mut String, pairs: &[coupling::Pair]) {
    for pair in pairs {
        let [a, b] = &pair.paths;
        let _ = writeln!(
            text,
            "- {} ({} commits) and {} ({}{}): {} together, {}%  {}",
            a.display(),
            pair.changes[0],
            b.display(),
            pair.changes[1],
            pair.siblings_shown(|_, name| name.to_string()),
            pair.shared,
            pair.percent(),
            pair.review.id()
        );
        previously(text, &pair.review);
    }
}

/// Why a finding reported again was reviewed before.
fn previously(text: &mut String, review: &Review) {
    if let Some(line) = &review.previously {
        let _ = writeln!(text, "  {line}");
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
            format_score(report.hotspots[rank - 1].score())
        );
    }
    score_history(&mut text, report, file);
    history(&mut text, report, file);
    dupes(&mut text, file.dupes.iter().copied(), None);
    plugin_errors(
        &mut text,
        &report.plugin_errors_in(file.versions).collect::<Vec<_>>(),
    );
    text
}

fn history(text: &mut String, report: &Report, file: &FileReport) {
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
}

/// The file's score now, its lowest and trend, and what costs it points.
fn score_history(text: &mut String, report: &Report, file: &FileReport) {
    let Some(health) = file.health() else {
        return;
    };
    let now = health.score.map_or("unscored".to_string(), format_score);
    match file.lowest() {
        Some((version, lowest)) => {
            let commit = &report.commits[version.commit];
            let _ = writeln!(
                text,
                "score       {now}, lowest {} on {} ({})",
                format_score(lowest),
                commit.date,
                &commit.id[..7]
            );
        }
        None => {
            let _ = writeln!(text, "score       {now}");
        }
    }
    score_trend(text, file);
    let mut label = "over limits";
    for line in scores::describe(&report.over_limits(health), false) {
        let _ = writeln!(text, "{label:<12}{line}");
        label = "";
    }
}

fn score_trend(text: &mut String, file: &FileReport) {
    // As shown, so a run of scores that only differ past the decimal is one.
    let mut trend: Vec<String> = file
        .scores()
        .map(|(_, score)| format_score(score))
        .collect();
    trend.dedup();
    let shown = &trend[trend.len().saturating_sub(TREND_SCORES)..];
    let cut = if trend.len() > TREND_SCORES {
        "… "
    } else {
        ""
    };
    let versions = file.scores().count();
    let plural = if versions == 1 { "" } else { "s" };
    let _ = writeln!(
        text,
        "trend       {cut}{} over {versions} scored version{plural}",
        shown.join(" → ")
    );
}

/// `cut` says how many groups were left out, if any were.
fn dupes<'a>(text: &mut String, groups: impl IntoIterator<Item = &'a Group>, cut: Option<String>) {
    let mut groups = groups.into_iter().peekable();
    if groups.peek().is_none() {
        return;
    }
    text.push_str("\n### Duplicated code: lines × copies\n");
    for group in groups {
        let _ = writeln!(
            text,
            "- {} × {}: {}  {}",
            group.lines(),
            group.copies.len(),
            copy_files(group).join(", "),
            group.review.id()
        );
        let _ = writeln!(
            text,
            "  {}",
            dupes::describe_differences(&group.differences)
        );
        if let Some(line) = dupes::describe_partial_fixes(&group.partial_fixes) {
            let _ = writeln!(text, "  {line}");
        }
        previously(text, &group.review);
    }
    if let Some(cut) = cut {
        let _ = writeln!(text, "{cut}");
    }
}

fn copy_files(group: &Group) -> Vec<String> {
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
    files
}

/// Each name's copies, with versions that differ in structure split by `|`.
fn namesakes(text: &mut String, namesakes: &[Namesakes]) {
    if namesakes.is_empty() {
        return;
    }
    text.push_str(
        "\n### Same name: private functions in several files, alike enough to be copies\n",
    );
    for namesake in namesakes.iter().take(TOP_FINDINGS) {
        let _ = writeln!(
            text,
            "- {}: {}  {}",
            namesake.name,
            namesake_copies(namesake),
            namesake.review.id()
        );
        let _ = writeln!(text, "  {}", namesake.describe());
        if let Some(line) = dupes::describe_partial_fixes(&namesake.partial_fixes) {
            let _ = writeln!(text, "  {line}");
        }
        previously(text, &namesake.review);
    }
    if namesakes.len() > TOP_FINDINGS {
        let _ = writeln!(
            text,
            "{TOP_FINDINGS} of {} names; workbench dupes lists all",
            namesakes.len()
        );
    }
}

/// The first few copies, with versions that differ in structure split by `|`.
fn namesake_copies(namesake: &Namesakes) -> String {
    let mut shown = 0;
    let mut versions: Vec<String> = Vec::new();
    for copies in &namesake.versions {
        let copies: Vec<String> = copies
            .iter()
            .take(MAX_FILES_PER_GROUP - shown)
            .map(|copy| {
                let (start, end) = (copy.lines.start(), copy.lines.end());
                format!("{}:{start}-{end}", copy.path.display())
            })
            .collect();
        shown += copies.len();
        if !copies.is_empty() {
            versions.push(copies.join(", "));
        }
    }
    let mut line = versions.join(" | ");
    if namesake.copies() > shown {
        let _ = write!(line, ", +{} more", namesake.copies() - shown);
    }
    line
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
            "- {} (at {}, {})",
            failure.error.message,
            &failure.commit.id[..7],
            failure.commit.date
        );
    }
    if failures.len() > SHOWN_PLUGIN_ERRORS {
        let _ = writeln!(text, "+{} more", failures.len() - SHOWN_PLUGIN_ERRORS);
    }
}

/// The first value, and the last, which is `None` where it's unknown now.
fn ends<T: Copy>(values: &[Option<T>]) -> Option<(T, Option<T>)> {
    let first = values.iter().flatten().next()?;
    Some((*first, values.last().copied().flatten()))
}
