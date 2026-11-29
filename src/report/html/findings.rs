use std::fmt::Write as _;

use super::{causes, escape, review_id, shown_of, Links};
use crate::config;
use crate::report::debt::{Trend, MIN_DEBT_CHANGE};
use crate::report::{Hotspot, Report, SHOWN_FINDINGS};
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

pub(super) fn hotspots_table<'a>(
    hotspots: impl IntoIterator<Item = &'a Hotspot>,
    config: config::Hotspots,
    links: &Links,
) -> String {
    let mut html = format!(
        "<h3>Hotspots (changes × debt in the last {} days, since any rewrite, for files changed at least {} times)</h3>\n<table>\n",
        config.window_days, config.min_changes
    );
    html.push_str("<tr><th>File</th><th class=\"num\">Debt</th><th class=\"num\">Changes</th><th class=\"num\">Priority</th><th>Over limits</th></tr>\n");
    for hotspot in hotspots {
        let _ = writeln!(
            html,
            "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            links.file(&hotspot.path, &escape(&hotspot.path.to_string_lossy())),
            hotspot.debt,
            hotspot.changes,
            hotspot.priority(),
            causes(&hotspot.causes, false)
        );
    }
    html.push_str("</table>\n");
    html
}

pub(super) fn trends_panel(report: &Report, links: &Links) -> String {
    let days = report.hotspot_config.window_days;
    let mut html = String::new();
    for (title, trends, moved) in [
        ("Debt rising", &report.getting_worse, "rose"),
        ("Debt falling", &report.getting_better, "fell"),
    ] {
        let _ = writeln!(html, "<h3>{title} (last {days} days)</h3>");
        html.push_str(&trends_table(trends, SHOWN_FINDINGS, moved, links));
        html.push_str(&shown_of(trends.len(), "files"));
    }
    html
}

/// The first `limit` trends, or a note that no file's debt `moved`.
pub(super) fn trends_table(trends: &[Trend], limit: usize, moved: &str, links: &Links) -> String {
    if trends.is_empty() {
        return format!(
            "<p class=\"meta\">No file's debt {moved} by {MIN_DEBT_CHANGE} or more.</p>\n"
        );
    }
    let mut html = String::from("<table>\n<tr><th>File</th><th class=\"num\">Change</th><th class=\"num\">Debt</th><th class=\"num\">Commits</th><th>Moved by</th></tr>\n");
    for trend in trends.iter().take(limit) {
        let _ = writeln!(
            html,
            "<tr><td>{}</td><td class=\"num\">{:+}</td><td class=\"num\">{} → {}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            links.file(&trend.path, &escape(&trend.path.to_string_lossy())),
            trend.change(),
            trend.from,
            trend.to,
            trend.commits,
            causes(&trend.causes, true)
        );
    }
    html.push_str("</table>\n");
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
            "<tr><td><code>{}</code>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&gap.role),
            review_id(&gap.review),
            escape(&gap.missing.join(", ")),
            links.file(&gap.example, &escape(&gap.example.to_string_lossy()))
        );
    }
    for scattered in &group.scattered {
        let _ = writeln!(
            html,
            "<tr><th colspan=\"3\"><code>{}</code> in a different place per sibling{}</th></tr>",
            escape(&scattered.kind),
            review_id(&scattered.review)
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
    html.push_str("<tr><th>File (commits)</th><th>File or directory (commits)</th><th class=\"num\">Together</th><th class=\"num\">Coupling</th><th>Id</th></tr>\n");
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
            "<tr><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}%</td><td>{}</td></tr>",
            place(0, ""),
            place(1, &pair.siblings_shown(|path, name| links.file(path, &escape(name)))),
            pair.shared,
            pair.percent(),
            review_id(&pair.review)
        );
    }
    html.push_str("</table>\n");
    html.push_str(&shown_of(report.coupling.len(), "pairs"));
    html
}
