use std::fmt::Write as _;

use super::findings::{hotspots_table, trends_table};
use super::measures::series;
use super::{plugin_errors, Links};
use crate::report::{format_value, Report, TOP_FINDINGS};

/// Where the repo stands: what `validate --warn` would say, its debt and how
/// it moved, and the first few hotspots and files getting worse.
pub(super) fn overview_panel(report: &Report, links: &Links) -> String {
    let mut html = status_table(report);
    html.push_str(&debt_summary(report));
    html.push_str(&top_findings(report, links));
    html.push_str(&plugin_errors(&report.plugin_errors()));
    html
}

fn status_table(report: &Report) -> String {
    let status = report.status();
    let mut html = String::from("<h2>Status at HEAD</h2>\n<table>\n");
    for (label, count, about) in [
        (
            "Failures",
            status.failures,
            "readings over a measure's fail limit",
        ),
        (
            "Warnings",
            status.warnings,
            "readings over warn, but not fail",
        ),
        (
            "Tool findings",
            status.tool_findings,
            "places worth a look, which can be reviewed",
        ),
        (
            "Stale reviews",
            status.stale_reviews,
            "reviews matching nothing now, which can be removed",
        ),
    ] {
        let _ = writeln!(
            html,
            "<tr><th>{label}</th><td class=\"num\">{count}</td><td class=\"meta\">{about}</td></tr>"
        );
    }
    html.push_str("</table>\n<p class=\"meta\"><code>workbench validate --warn</code> checks the working tree rather than HEAD, and only with the tools the config runs in it.</p>\n");
    html
}

/// Debt now, and how it moved.
fn debt_summary(report: &Report) -> String {
    let mut html = String::from("<h2>Debt</h2>\n");
    let start = report.first_in_window.saturating_sub(1);
    let first = report.debt[start..].iter().flatten().next();
    if let (Some(first), Some(now)) = (first, report.debt.last().copied().flatten()) {
        let _ = writeln!(
            html,
            "<p>{} per 1,000 lines now, from {} at the start of the last {} days.</p>",
            format_value(now),
            format_value(*first),
            report.hotspot_config.window_days
        );
    }
    html.push_str("<div class=\"charts\">\n");
    html.push_str(&series(
        &report.commits,
        "Debt per 1,000 lines",
        report.debt.clone(),
    ));
    html.push_str("</div>\n");
    html
}

/// The first few hotspots and files getting worse.
fn top_findings(report: &Report, links: &Links) -> String {
    let mut html = String::new();
    let hotspots: Vec<_> = report.listed_hotspots().collect();
    if !hotspots.is_empty() {
        html.push_str(&hotspots_table(
            hotspots.iter().copied().take(TOP_FINDINGS),
            report.hotspot_config,
            links,
        ));
    }
    let _ = writeln!(
        html,
        "<h3>Debt rising (last {} days)</h3>",
        report.hotspot_config.window_days
    );
    html.push_str(&trends_table(
        &report.getting_worse,
        TOP_FINDINGS,
        "rose",
        links,
    ));
    html.push_str(
        "<p class=\"meta\">The Debt tab lists more, and the files whose debt fell.</p>\n",
    );
    html
}
