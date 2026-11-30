use std::fmt::Write as _;

use super::chart::chart;
use super::{escape, Links};
use crate::git::Commit;
use crate::report::by_measure::{Counts, MeasureReport};
use crate::report::Report;

/// Each measure: what it's for, its limits and costs, its readings over them
/// now and over time, and its worst readings.
pub(super) fn measures_panel(report: &Report, links: &Links) -> String {
    if report.measure_reports.is_empty() {
        return "<p class=\"meta\">No measures are configured in <code>.workbench/config.toml</code>.</p>\n".to_string();
    }
    let mut html = String::new();
    for measure in &report.measure_reports {
        html.push_str(&measure_section(&report.commits, measure, links));
    }
    html
}

fn measure_section(commits: &[Commit], report: &MeasureReport, links: &Links) -> String {
    let m = &report.measure;
    let mut html = format!(
        "<h2>{}</h2>\n<p class=\"meta\">{}</p>\n",
        escape(&report.name),
        escape(&m.about)
    );
    let _ = writeln!(
        html,
        "<table>\n<tr><th>Warn over</th><th>Fail over</th><th class=\"num\">Over warn</th><th class=\"num\">Over fail</th><th class=\"num\">Debt</th></tr>\n\
         <tr><td>{} (costs {})</td><td>{} (costs {})</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>\n</table>",
        m.warn, m.warn_cost, m.fail, m.fail_cost, report.now.over_warn, report.now.over_fail, report.debt
    );

    html.push_str("<div class=\"charts\">\n");
    let count = |pick: fn(&Counts) -> usize| -> Vec<Option<f64>> {
        report
            .history
            .iter()
            .map(|counts| counts.as_ref().map(|c| pick(c) as f64))
            .collect()
    };
    html.push_str(&series(
        commits,
        "Readings over warn",
        count(|c| c.over_warn),
    ));
    html.push_str(&series(
        commits,
        "Readings over fail",
        count(|c| c.over_fail),
    ));
    if let Some(totals) = &report.totals {
        let values = totals.iter().map(|t| t.map(|t| t as f64)).collect();
        html.push_str(&series(commits, "Total in all files", values));
    }
    html.push_str("</div>\n");
    html.push_str(&worst_table(report, links));
    html
}

fn worst_table(report: &MeasureReport, links: &Links) -> String {
    if report.worst.is_empty() {
        return "<p class=\"meta\">No reading is over warn.</p>\n".to_string();
    }
    let mut html = String::from("<h3>Worst readings</h3>\n<table>\n<tr><th>File</th><th>Function</th><th class=\"num\">Value</th></tr>\n");
    for worst in &report.worst {
        let level = if worst.value > report.measure.fail {
            "fail"
        } else {
            "warn"
        };
        let _ = writeln!(
            html,
            "<tr><td>{}</td><td>{}</td><td class=\"num\">{} <span class=\"meta\">over {level}</span></td></tr>",
            links.file(&worst.path, &escape(&worst.path.to_string_lossy())),
            worst.function.as_deref().map_or(String::new(), escape),
            worst.value
        );
    }
    html.push_str("</table>\n");
    html
}

/// A titled chart, or nothing where there's no value to draw.
pub(super) fn series(commits: &[Commit], title: &str, values: Vec<Option<f64>>) -> String {
    if values.iter().all(Option::is_none) {
        return String::new();
    }
    let points: Vec<(i64, Option<f64>)> = commits.iter().map(|c| c.time).zip(values).collect();
    format!(
        "<div><h3>{}</h3>\n{}</div>\n",
        escape(title),
        chart(commits, &points)
    )
}
