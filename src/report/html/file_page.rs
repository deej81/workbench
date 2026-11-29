use std::fmt::Write as _;

use super::chart::chart;
use super::dupes::dupes_table;
use super::page::page;
use super::{causes, escape, url_path, Links};
use crate::git::Commit;
use crate::measures::built_in::Measures;
use crate::measures::history::Version;
use crate::measures::Health;
use crate::report::{FileReport, Report};

type Measure = fn(&Measures) -> usize;

pub(super) fn render_file(
    report: &Report,
    file: &FileReport,
    links: &Links,
    report_name: &str,
) -> String {
    let path = escape(&file.path.to_string_lossy());
    let name = escape(&report.name);
    let mut html = format!(
        "<p class=\"meta\"><a href=\"{}{}\">{name}</a></p>\n<h1>{path}</h1>\n<table>\n",
        links.up,
        url_path(report_name)
    );
    // Debt first, as the README introduces it, then what the file is.
    let health = file.health();
    html.push_str(&debt_facts(report, file, health));
    html.push_str(&over_limits_row(report, health));
    html.push_str(&facts(report, file));
    if file.committed() {
        html.push_str(&fact("Peak lines", file.peak().to_string()));
        html.push_str("</table>\n");
        html.push_str(&charts(report, file));
    } else {
        html.push_str(&fact("History", "Not committed yet".to_string()));
        html.push_str("</table>\n");
    }
    if !file.dupes.is_empty() {
        html.push_str(&dupes_table(report, file.dupes.iter().copied(), links));
    }
    page(&format!("{path} · {name} · workbench"), &html)
}

fn fact(label: &str, value: String) -> String {
    format!("<tr><th>{label}</th><td class=\"num\">{value}</td></tr>\n")
}

fn facts(report: &Report, file: &FileReport) -> String {
    let mut html = String::new();
    if let Some(language) = file.language {
        html.push_str(&fact("Language", language.to_string()));
    }
    html.push_str(&fact("Lines", file.measures.lines.to_string()));
    html.push_str(&fact("Complexity", file.measures.complexity.to_string()));
    html.push_str(&fact(
        &format!(
            "Changes in the last {} days, since any rewrite",
            report.hotspot_config.window_days
        ),
        file.changes.to_string(),
    ));
    if let Some(rank) = file.rank {
        html.push_str(&fact(
            "Hotspot rank",
            format!("{rank} of {}", report.hotspots.len()),
        ));
        html.push_str(&fact(
            "Hotspot priority",
            report.hotspots[rank - 1].priority().to_string(),
        ));
    }
    html
}

fn debt_facts(report: &Report, file: &FileReport, health: Option<&Health>) -> String {
    let mut html = String::new();
    if let Some(health) = health {
        html.push_str(&fact(
            "Debt",
            health
                .debt
                .map_or("Unknown".to_string(), |debt| debt.to_string()),
        ));
    }
    if let Some((version, highest)) = file.highest() {
        let commit = &report.commits[version.commit];
        html.push_str(&fact(
            "Highest debt",
            format!("{highest} on {} ({})", commit.date, &commit.id[..7]),
        ));
    }
    html
}

/// The readings making up a file's debt now, as a fact row, if any are.
fn over_limits_row(report: &Report, health: Option<&Health>) -> String {
    let Some(health) = health else {
        return String::new();
    };
    let causes = causes(&report.over_limits(health), false);
    if causes.is_empty() {
        return String::new();
    }
    format!("<tr><th>Over limits</th><td>{causes}</td></tr>\n")
}

fn charts(report: &Report, file: &FileReport) -> String {
    let mut html = String::from("<div class=\"charts\">\n<div><h3>Debt</h3>");
    html.push_str(&chart(
        &report.commits,
        &version_points(&report.commits, file.versions, |v| {
            Some(v.health.as_ref()?.debt? as f64)
        }),
    ));
    html.push_str("</div>\n");
    let measures: [(&str, Measure); 2] = [("Lines", |m| m.lines), ("Complexity", |m| m.complexity)];
    for (title, measure) in measures {
        let _ = writeln!(html, "<div><h3>{title}</h3>");
        html.push_str(&chart(
            &report.commits,
            &version_points(&report.commits, file.versions, |v| {
                v.measures.as_ref().map(|m| measure(m) as f64)
            }),
        ));
        html.push_str("</div>\n");
    }
    html.push_str("</div>\n");
    html
}

/// Chart points for one of a file's measures, drawn as if it were plotted at every
/// commit, but with points only either side of each change to keep pages small.
fn version_points(
    commits: &[Commit],
    versions: &[Version],
    value: impl Fn(&Version) -> Option<f64>,
) -> Vec<(i64, Option<f64>)> {
    let mut points = Vec::new();
    let mut previous: Option<&Version> = None;
    for version in versions {
        if let Some(previous) = previous.filter(|p| p.commit + 1 < version.commit) {
            points.push((commits[version.commit - 1].time, value(previous)));
        }
        points.push((commits[version.commit].time, value(version)));
        previous = Some(version);
    }
    if let (Some(last), Some(head)) = (previous, commits.last()) {
        if last.commit + 1 < commits.len() {
            points.push((head.time, value(last)));
        }
    }
    points
}
