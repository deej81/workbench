use std::fmt::Write as _;

use super::{causes, escape, shown_of, Links};
use crate::config;
use crate::report::scores::MIN_SCORE_CHANGE;
use crate::report::{format_score, Hotspot, Report, SHOWN_FINDINGS};
use crate::tools::coupling::MIN_SHARED_COMMITS;
use crate::tools::layout;

pub(super) fn hotspots_panel(
    hotspots: &[&Hotspot],
    config: config::Hotspots,
    links: &Links,
) -> String {
    if hotspots.is_empty() {
        return format!(
            "<p class=\"meta\">No code changed at least {} times in the last {} days.</p>\n",
            config.min_changes, config.window_days
        );
    }
    let mut html = hotspots_table(hotspots.iter().copied().take(SHOWN_FINDINGS), config, links);
    html.push_str(&shown_of(hotspots.len(), "hotspots"));
    html
}

fn hotspots_table<'a>(
    hotspots: impl IntoIterator<Item = &'a Hotspot>,
    config: config::Hotspots,
    links: &Links,
) -> String {
    let mut html = format!(
        "<h3>Hotspots (changes × points lost in the last {} days, since any rewrite, for files changed at least {} times)</h3>\n<table>\n",
        config.window_days, config.min_changes
    );
    html.push_str("<tr><th>File</th><th class=\"num\">Health</th><th class=\"num\">Changes</th><th class=\"num\">Score</th><th>Over limits</th></tr>\n");
    for hotspot in hotspots {
        let _ = writeln!(
            html,
            "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            links.file(&hotspot.path, &escape(&hotspot.path.to_string_lossy())),
            format_score(hotspot.health),
            hotspot.changes,
            format_score(hotspot.score()),
            causes(&hotspot.causes, false)
        );
    }
    html.push_str("</table>\n");
    html
}

pub(super) fn trends_panel(report: &Report, links: &Links) -> String {
    let days = report.hotspot_config.window_days;
    let mut html = String::new();
    for (title, trends, none) in [
        ("Getting worse", &report.getting_worse, "fell"),
        ("Getting better", &report.getting_better, "rose"),
    ] {
        let _ = writeln!(html, "<h3>{title} (last {days} days)</h3>");
        if trends.is_empty() {
            let _ = writeln!(
                html,
                "<p class=\"meta\">No file's score {none} by {MIN_SCORE_CHANGE} or more.</p>"
            );
            continue;
        }
        html.push_str("<table>\n<tr><th>File</th><th class=\"num\">Change</th><th class=\"num\">Score</th><th class=\"num\">Commits</th><th>Moved by</th></tr>\n");
        for trend in trends.iter().take(SHOWN_FINDINGS) {
            let _ = writeln!(
                html,
                "<tr><td>{}</td><td class=\"num\">{:+.1}</td><td class=\"num\">{} → {}</td><td class=\"num\">{}</td><td>{}</td></tr>",
                links.file(&trend.path, &escape(&trend.path.to_string_lossy())),
                trend.change(),
                format_score(trend.from),
                format_score(trend.to),
                trend.commits,
                causes(&trend.causes, true)
            );
        }
        html.push_str("</table>\n");
        html.push_str(&shown_of(trends.len(), "files"));
    }
    html
}

pub(super) fn layout_panel(groups: &[layout::Group], links: &Links) -> String {
    let groups: Vec<&layout::Group> = groups.iter().filter(|g| g.has_findings()).collect();
    if groups.is_empty() {
        return "<p class=\"meta\">No siblings laid out differently.</p>\n".to_string();
    }
    let mut html = String::from(
        "<p class=\"meta\">Features built alike, where most keep a kind of file in one place. <code>{}</code> stands for each feature's name.</p>\n",
    );
    for group in groups {
        html.push_str(&layout_table(group, links));
    }
    html
}

fn layout_table(group: &layout::Group, links: &Links) -> String {
    let mut html = format!(
        "<h3>{} <span class=\"meta\">({} roles shared by all)</span></h3>\n<table>\n",
        escape(&group.siblings.join(", ")),
        group.shared_roles
    );
    if !group.gaps.is_empty() {
        html.push_str("<tr><th>Missing</th><th>For</th><th>Like</th></tr>\n");
    }
    for gap in &group.gaps {
        let _ = writeln!(
            html,
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
            escape(&gap.role),
            escape(&gap.missing.join(", ")),
            links.file(&gap.example, &escape(&gap.example.to_string_lossy()))
        );
    }
    for scattered in &group.scattered {
        let _ = writeln!(
            html,
            "<tr><th colspan=\"3\"><code>{}</code> in a different place per sibling</th></tr>",
            escape(&scattered.kind)
        );
        for (role, siblings) in &scattered.places {
            let _ = writeln!(
                html,
                "<tr><td colspan=\"2\"><code>{}</code></td><td>{}</td></tr>",
                escape(role),
                escape(&siblings.join(", "))
            );
        }
    }
    html.push_str("</table>\n");
    html
}

pub(super) fn coupling_panel(report: &Report, links: &Links) -> String {
    let days = report.hotspot_config.window_days;
    if report.coupling.is_empty() {
        return format!(
            "<p class=\"meta\">No files apart changed together in {MIN_SHARED_COMMITS} or more commits in the last {days} days.</p>\n"
        );
    }
    let mut html = format!(
        "<h3>Files apart that changed together (last {days} days)</h3>\n<p class=\"meta\">Coupling is the share of the less-changed side's commits that changed the other too. A directory stands for the files listed with it, each with its commits together.</p>\n<table>\n"
    );
    html.push_str("<tr><th>File (commits)</th><th>File or directory (commits)</th><th class=\"num\">Together</th><th class=\"num\">Coupling</th></tr>\n");
    for pair in report.coupling.iter().take(SHOWN_FINDINGS) {
        let place = |i: usize, siblings: &str| {
            let path = &pair.paths[i];
            let name = escape(&path.to_string_lossy());
            format!(
                "{} ({}{siblings})",
                links.file(path, &name),
                pair.changes[i]
            )
        };
        let _ =
            writeln!(
            html,
            "<tr><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}%</td></tr>",
            place(0, ""),
            place(1, &pair.siblings_shown(|path, name| links.file(path, &escape(name)))),
            pair.shared,
            pair.percent()
        );
    }
    html.push_str("</table>\n");
    html.push_str(&shown_of(report.coupling.len(), "pairs"));
    html
}
