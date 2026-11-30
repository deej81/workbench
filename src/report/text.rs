mod findings;

use std::fmt::Write as _;

use super::by_measure::MeasureReport;
use super::debt::Trend;
use super::{
    debt, format_value, FileReport, PluginFailure, Report, SHOWN_PLUGIN_ERRORS, TOP_FINDINGS,
};
use crate::measures::stats::Summary;
pub use findings::{coupling, layout, COUPLING_KEY};
use findings::{dupes, tool_findings};

// Enough to see which way a file is going; the HTML report charts them all.
const TREND_DEBTS: usize = 8;

/// The report as compact plain text, for agents to read in few tokens. In the
/// order the README introduces things: where the repo stands, debt, measures,
/// tool findings, then statistics.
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

    status(&mut text, report);
    plugin_errors(&mut text, &report.plugin_errors());
    debt_section(&mut text, report);
    measures(&mut text, report);
    tool_findings(&mut text, report);
    statistics(&mut text, report);
    text
}

/// What `validate --warn` would say at HEAD.
fn status(text: &mut String, report: &Report) {
    let status = report.status();
    let _ = writeln!(
        text,
        "\n## Status at HEAD\n{} failures, {} warnings, {} tool findings, {} stale reviews",
        status.failures, status.warnings, status.tool_findings, status.stale_reviews
    );
}

/// Where the hotspot window starts showing a point: the state the commit
/// before it left, as the first commit says more about a repo's early
/// prototypes than where it's heading.
fn window_start(report: &Report) -> usize {
    report.first_in_window.saturating_sub(1)
}

fn debt_section(text: &mut String, report: &Report) {
    let days = report.hotspot_config.window_days;
    text.push_str("\n## Debt\n");
    if let Some((first, now)) = ends(&report.debt[window_start(report)..]) {
        let now = now.map_or("unknown".to_string(), format_value);
        let _ = writeln!(
            text,
            "{} per 1,000 lines now, from {} {days} days ago",
            now,
            format_value(first)
        );
    }
    hotspots(text, report);
    trends(text, "Debt rising", &report.getting_worse, days);
    trends(text, "Debt falling", &report.getting_better, days);
}

/// Each measure's limits, its readings over them now, and its worst.
fn measures(text: &mut String, report: &Report) {
    text.push_str("\n## Measures\n");
    let start = window_start(report);
    for m in &report.measure_reports {
        let limits = &m.measure;
        let _ = writeln!(
            text,
            "\n### {}: warn over {} (costs {}), fail over {} (costs {})\n{} over warn, {} over fail, {} debt",
            m.name,
            limits.warn,
            limits.warn_cost,
            limits.fail,
            limits.fail_cost,
            m.now.over_warn,
            m.now.over_fail,
            m.debt
        );
        if let Some((first, now)) = m.totals.as_ref().and_then(|t| ends(&t[start..])) {
            let now = now.map_or("unknown".to_string(), |n| n.to_string());
            let _ = writeln!(
                text,
                "total in all files {first} → {now} over {} days",
                report.hotspot_config.window_days
            );
        }
        worst(text, m);
    }
}

fn worst(text: &mut String, report: &MeasureReport) {
    for worst in report.worst.iter().take(TOP_FINDINGS) {
        let level = if worst.value > report.measure.fail {
            "fail"
        } else {
            "warn"
        };
        let function = worst
            .function
            .as_deref()
            .map_or(String::new(), |f| format!("  {f}"));
        let _ = writeln!(
            text,
            "{:>6}  {}{function}  (over {level})",
            worst.value,
            worst.path.display()
        );
    }
}

fn statistics(text: &mut String, report: &Report) {
    // The commit count shows when the window is too thin to show a trend, as in
    // a slow-moving repo, which can widen it with `window_days`.
    let in_window = report.commits.len() - report.first_in_window;
    let plural = if in_window == 1 { "" } else { "s" };
    let _ = writeln!(
        text,
        "\n## Statistics (last {} days, {in_window} commit{plural}; no limits apply)",
        report.hotspot_config.window_days
    );
    let start = window_start(report);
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
    }
}

fn hotspots(text: &mut String, report: &Report) {
    let hotspots: Vec<_> = report.listed_hotspots().collect();
    if !hotspots.is_empty() {
        let _ = writeln!(
            text,
            "\n### Hotspots: changes × debt in the last {} days, for files changed at least {} times\n  priority  debt  changes  path",
            report.hotspot_config.window_days,
            report.hotspot_config.min_changes
        );
        for hotspot in hotspots.iter().take(TOP_FINDINGS) {
            let _ = writeln!(
                text,
                "{:>10}{:>6}{:>9}  {}",
                hotspot.priority(),
                hotspot.debt,
                hotspot.changes,
                hotspot.path.display()
            );
            for line in debt::describe(&hotspot.causes, false) {
                let _ = writeln!(text, "{:27}{line}", "");
            }
        }
        if hotspots.len() > TOP_FINDINGS {
            let _ = writeln!(text, "{TOP_FINDINGS} of {} hotspots", hotspots.len());
        }
    }
}

fn trends(text: &mut String, title: &str, trends: &[Trend], days: usize) {
    if trends.is_empty() {
        return;
    }
    let _ = writeln!(text, "\n### {title} (last {days} days)");
    for trend in trends.iter().take(TOP_FINDINGS) {
        let plural = if trend.commits == 1 { "" } else { "s" };
        let _ = writeln!(
            text,
            "{:>6}  {}  {} → {}  in {} commit{plural}",
            format!("{:+}", trend.change()),
            trend.path.display(),
            trend.from,
            trend.to,
            trend.commits
        );
        for line in debt::describe(&trend.causes, true) {
            let _ = writeln!(text, "{:8}{line}", "");
        }
    }
    if trends.len() > TOP_FINDINGS {
        let _ = writeln!(text, "{TOP_FINDINGS} of {} files", trends.len());
    }
}

/// What the report knows about one file, in the same style as `report`.
pub fn file(report: &Report, file: &FileReport) -> String {
    let mut text = format!("# {}\n", file.path.display());
    // Debt first, as the README introduces it, then what the file is.
    debt_history(&mut text, report, file);
    if let Some(rank) = file.rank {
        let _ = writeln!(
            text,
            "hotspot     #{rank} of {}, priority {}",
            report.hotspots.len(),
            report.hotspots[rank - 1].priority()
        );
    }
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

/// The file's debt now, its highest and trend, and what makes it up.
fn debt_history(text: &mut String, report: &Report, file: &FileReport) {
    let Some(health) = file.health() else {
        return;
    };
    let now = health
        .debt
        .map_or("unknown".to_string(), |debt| debt.to_string());
    match file.highest() {
        Some((version, highest)) => {
            let commit = &report.commits[version.commit];
            let _ = writeln!(
                text,
                "debt        {now}, highest {highest} on {} ({})",
                commit.date,
                &commit.id[..7]
            );
        }
        None => {
            let _ = writeln!(text, "debt        {now}");
        }
    }
    debt_trend(text, file);
    let mut label = "over limits";
    for line in debt::describe(&report.over_limits(health), false) {
        let _ = writeln!(text, "{label:<12}{line}");
        label = "";
    }
}

fn debt_trend(text: &mut String, file: &FileReport) {
    let mut trend: Vec<String> = file.debts().map(|(_, debt)| debt.to_string()).collect();
    trend.dedup();
    let shown = &trend[trend.len().saturating_sub(TREND_DEBTS)..];
    let cut = if trend.len() > TREND_DEBTS {
        "… "
    } else {
        ""
    };
    let versions = file.debts().count();
    let plural = if versions == 1 { "" } else { "s" };
    let _ = writeln!(
        text,
        "trend       {cut}{} over {versions} version{plural}",
        shown.join(" → ")
    );
}

/// How many versions have no debt worked out because a repo's own measure failed, and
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
