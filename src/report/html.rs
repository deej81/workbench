use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use super::scores::{self, Cause, MIN_SCORE_CHANGE};
use super::{
    format_score, format_value, FileReport, Hotspot, PluginFailure, Report, SHOWN_FINDINGS,
    SHOWN_PLUGIN_ERRORS,
};
use crate::config;
use crate::dupes::{self, Group, Location, Namesakes, PartialFix};
use crate::files::Measures;
use crate::health::Health;
use crate::history::{Commit, Version};
use crate::layout;

const WIDTH: f64 = 400.0;
const HEIGHT: f64 = 180.0;
const LEFT: f64 = 48.0;
const RIGHT: f64 = 8.0;
const TOP: f64 = 8.0;
const BOTTOM: f64 = 24.0;
/// Marks a pages directory as workbench's, so it can be cleared without risking
/// an unrelated directory that happens to sit beside an `--out` path.
const PAGES_MARKER: &str = ".workbench-pages";

type Measure = fn(&Measures) -> usize;

/// Writes the report to `out`, and a page for each file it highlights to a
/// directory beside it named after the report, e.g. `report-files/`. Naming it
/// after the report stops two reports in one directory clearing each other's
/// pages, and keeping it beside the report lets relative links work from disk.
pub fn write(report: &Report, out: &Path) -> io::Result<()> {
    let dir = out.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(dir)?;
    let pages_name = format!(
        "{}-files",
        out.file_stem().unwrap_or_default().to_string_lossy()
    );
    let pages_dir = dir.join(&pages_name);
    if pages_dir.exists() {
        if !pages_dir.join(PAGES_MARKER).exists() {
            return Err(io::Error::other(format!(
                "{} exists but wasn't created by workbench; remove it or choose another --out",
                pages_dir.display()
            )));
        }
        // Files that drop out of the report would otherwise keep unlinked pages.
        fs::remove_dir_all(&pages_dir)?;
    }
    fs::create_dir_all(&pages_dir)?;
    fs::write(pages_dir.join(PAGES_MARKER), "")?;
    let pages = report.highlighted_files();
    let links = Links {
        pages: &pages,
        pages_dir: &pages_name,
        up: String::new(),
    };
    fs::write(out, render(report, &links))?;

    let report_name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for path in &pages {
        let file = report.file(path).expect("highlighted files have a report");
        let mut page = pages_dir.join(path).into_os_string();
        page.push(".html");
        let page = Path::new(&page);
        fs::create_dir_all(page.parent().expect("pages are inside pages_dir"))?;
        let links = Links {
            pages: &pages,
            pages_dir: &pages_name,
            up: "../".repeat(path.components().count()),
        };
        fs::write(page, render_file(report, &file, &links, &report_name))?;
    }
    Ok(())
}

/// Links from one page to the file pages, relative so they work from disk.
struct Links<'a> {
    pages: &'a BTreeSet<&'a Path>,
    pages_dir: &'a str,
    /// From the current page back to the report's directory.
    up: String,
}

impl Links<'_> {
    fn file(&self, path: &Path, text: &str) -> String {
        if !self.pages.contains(path) {
            return text.to_string();
        }
        format!(
            r#"<a href="{}{}/{}.html">{text}</a>"#,
            self.up,
            url_path(self.pages_dir),
            url_path(&path.to_string_lossy())
        )
    }
}

fn render(report: &Report, links: &Links) -> String {
    let name = escape(&report.name);
    let commits = &report.commits;
    let mut html = format!("<h1>{name}</h1>\n");
    if let (Some(first), Some(last)) = (commits.first(), commits.last()) {
        let _ = writeln!(
            html,
            r#"<p class="meta">{} commits, {} to {}</p>"#,
            commits.len(),
            first.date,
            last.date
        );
    }

    let hotspots: Vec<&Hotspot> = report.listed_hotspots().collect();
    let layout_findings: usize = report
        .layout
        .iter()
        .map(|g| g.gaps.len() + g.scattered.len())
        .sum();
    let findings = [
        (
            "hotspots",
            "Hotspots",
            hotspots.len(),
            hotspots_panel(&hotspots, report.hotspot_config, links),
        ),
        (
            "trends",
            "Getting worse",
            report.getting_worse.len(),
            trends_panel(report, links),
        ),
        (
            "duplication",
            "Duplication",
            report.groups.len(),
            duplication_panel(report, links),
        ),
        (
            "layout",
            "Layout",
            layout_findings,
            layout_panel(&report.layout, links),
        ),
    ];

    // Radio buttons rather than script, so tabs work from disk too.
    html.push_str("<div class=\"tabs\">\n");
    html.push_str(&tab("metrics", "Metrics", None, true));
    html.push_str("<span class=\"tab-group\">Findings</span>\n");
    for (id, label, count, _) in &findings {
        html.push_str(&tab(id, label, Some(*count), false));
    }
    html.push_str("</div>\n<style>\n");
    for id in ["metrics"].into_iter().chain(findings.iter().map(|f| f.0)) {
        let _ = writeln!(
            html,
            "body:has(#tab-{id}:checked) #panel-{id} {{ display: block; }}"
        );
    }
    html.push_str("</style>\n");

    html.push_str("<div class=\"panel\" id=\"panel-metrics\">\n");
    html.push_str(&metrics_panel(report));
    html.push_str("</div>\n");
    for (id, _, _, panel) in &findings {
        let _ = writeln!(
            html,
            "<div class=\"panel\" id=\"panel-{id}\">\n{panel}</div>"
        );
    }
    html.push_str(&plugin_errors(&report.plugin_errors()));
    page(&format!("{name} · workbench"), &html)
}

/// How many versions went unscored because a repo's own measure failed, and
/// the first few, so a broken measure can be fixed.
fn plugin_errors(failures: &[PluginFailure]) -> String {
    if failures.is_empty() {
        return String::new();
    }
    let plural = if failures.len() == 1 { "" } else { "s" };
    let mut html = format!("<h2>{} plugin error{plural}</h2>\n<ul>\n", failures.len());
    for failure in failures.iter().take(SHOWN_PLUGIN_ERRORS) {
        let _ = writeln!(
            html,
            "<li>{} (at {}, {})</li>",
            escape(&failure.error.message),
            &failure.commit.id[..7],
            failure.commit.date
        );
    }
    if failures.len() > SHOWN_PLUGIN_ERRORS {
        let _ = writeln!(
            html,
            "<li>+{} more</li>",
            failures.len() - SHOWN_PLUGIN_ERRORS
        );
    }
    html.push_str("</ul>\n");
    html
}

fn tab(id: &str, label: &str, count: Option<usize>, checked: bool) -> String {
    let checked = if checked { " checked" } else { "" };
    let count = count.map_or(String::new(), |n| {
        format!(" <span class=\"count\">{n}</span>")
    });
    format!(
        "<input type=\"radio\" name=\"tab\" id=\"tab-{id}\"{checked}><label for=\"tab-{id}\">{label}{count}</label>\n"
    )
}

fn metrics_panel(report: &Report) -> String {
    let commits = &report.commits;
    let mut html = String::new();
    for section in &report.sections {
        let _ = writeln!(html, "<h2>{}</h2>", section.name);
        html.push_str("<div class=\"charts\">\n");
        for metric in section.metrics() {
            let _ = writeln!(html, "<div><h3>{}</h3>", metric.html_label);
            let points: Vec<(i64, Option<f64>)> = commits
                .iter()
                .zip(&section.points)
                .map(|(commit, point)| (commit.time, point.as_ref().and_then(metric.value)))
                .collect();
            html.push_str(&chart(commits, &points));
            html.push_str("</div>\n");
        }
        let mut series = |title: &str, values: Vec<Option<f64>>| {
            if values.iter().all(Option::is_none) {
                return;
            }
            let _ = writeln!(html, "<div><h3>{}</h3>", escape(title));
            let points: Vec<(i64, Option<f64>)> =
                commits.iter().map(|c| c.time).zip(values).collect();
            html.push_str(&chart(commits, &points));
            html.push_str("</div>\n");
        };
        series("Score, weighted by lines", section.scores.clone());
        for (measure, totals) in &section.totals {
            let values = totals.iter().map(|t| t.map(|t| t as f64)).collect();
            series(&format!("{measure}, in all files"), values);
        }
        html.push_str("</div>\n");
    }
    html
}

fn hotspots_panel(hotspots: &[&Hotspot], config: config::Hotspots, links: &Links) -> String {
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

fn duplication_panel(report: &Report, links: &Links) -> String {
    if report.groups.is_empty() && report.namesakes.is_empty() {
        return "<p class=\"meta\">No duplicated code found.</p>\n".to_string();
    }
    let mut html = String::new();
    if !report.groups.is_empty() {
        html.push_str(&dupes_table(
            report,
            report.groups.iter().take(SHOWN_FINDINGS),
            links,
        ));
        html.push_str(&shown_of(report.groups.len(), "groups"));
        let _ = writeln!(
            html,
            "<p class=\"meta\">{} duplicated lines in all.</p>",
            report.duplicated_lines()
        );
    }
    if !report.namesakes.is_empty() {
        html.push_str(&namesakes_table(&report.namesakes, links));
        html.push_str(&shown_of(report.namesakes.len(), "names"));
    }
    let _ = writeln!(html, "<p class=\"meta\">{}</p>", escape(dupes::SCOPE));
    html
}

fn namesakes_table(namesakes: &[Namesakes], links: &Links) -> String {
    let mut html = String::from(
        "<h3>Same name</h3>\n<p class=\"meta\">Private functions in several files, alike enough to be copies.</p>\n<table>\n<tr><th>Name</th><th>Copies</th></tr>\n",
    );
    for namesake in namesakes.iter().take(SHOWN_FINDINGS) {
        let versions: Vec<String> = namesake
            .versions
            .iter()
            .map(|copies| copy_links(copies, links).join("<br>"))
            .collect();
        let _ = writeln!(
            html,
            "<tr><td><code>{}</code></td><td>{}<p class=\"meta\">{}</p>{}</td></tr>",
            escape(&namesake.name),
            versions.join("<hr>"),
            escape(&namesake.describe()),
            fix_line(&namesake.partial_fixes)
        );
    }
    html.push_str("</table>\n");
    html
}

fn copy_links(copies: &[Location], links: &Links) -> Vec<String> {
    copies
        .iter()
        .map(|copy| {
            let text = format!(
                "{}:{}-{}",
                escape(&copy.path.to_string_lossy()),
                copy.lines.start(),
                copy.lines.end()
            );
            links.file(&copy.path, &text)
        })
        .collect()
}

fn fix_line(partial_fixes: &[PartialFix]) -> String {
    dupes::describe_partial_fixes(partial_fixes)
        .map(|line| format!("<p class=\"meta\">{}</p>", escape(&line)))
        .unwrap_or_default()
}

/// Says how many of `total` a capped table left out, if any.
fn shown_of(total: usize, things: &str) -> String {
    if total > SHOWN_FINDINGS {
        format!("<p class=\"meta\">{SHOWN_FINDINGS} of {total} {things}.</p>\n")
    } else {
        String::new()
    }
}

fn layout_panel(groups: &[layout::Group], links: &Links) -> String {
    let groups: Vec<&layout::Group> = groups.iter().filter(|g| g.has_findings()).collect();
    if groups.is_empty() {
        return "<p class=\"meta\">No siblings laid out differently.</p>\n".to_string();
    }
    let mut html = String::from(
        "<p class=\"meta\">Features built alike, where most keep a kind of file in one place. <code>{}</code> stands for each feature's name.</p>\n",
    );
    for group in groups {
        let _ = writeln!(
            html,
            "<h3>{} <span class=\"meta\">({} roles shared by all)</span></h3>\n<table>",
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
    }
    html
}

fn render_file(report: &Report, file: &FileReport, links: &Links, report_name: &str) -> String {
    let path = escape(&file.path.to_string_lossy());
    let name = escape(&report.name);
    let mut html = format!(
        "<p class=\"meta\"><a href=\"{}{}\">{name}</a></p>\n<h1>{path}</h1>\n<table>\n",
        links.up,
        url_path(report_name)
    );
    let mut fact = |label: &str, value: String| {
        let _ = writeln!(
            html,
            "<tr><th>{label}</th><td class=\"num\">{value}</td></tr>"
        );
    };
    if let Some(language) = file.language {
        fact("Language", language.to_string());
    }
    fact("Lines", file.measures.lines.to_string());
    fact("Complexity", file.measures.complexity.to_string());
    fact(
        &format!(
            "Changes in the last {} days, since any rewrite",
            report.hotspot_config.window_days
        ),
        file.changes.to_string(),
    );
    if let Some(rank) = file.rank {
        fact(
            "Hotspot rank",
            format!("{rank} of {}", report.hotspots.len()),
        );
        fact(
            "Hotspot score",
            format_score(report.hotspots[rank - 1].score()),
        );
    }
    let health = file.health();
    if let Some(health) = health {
        fact(
            "Score",
            health.score.map_or("Unscored".to_string(), format_score),
        );
    }
    if let Some((version, lowest)) = file.lowest() {
        let commit = &report.commits[version.commit];
        fact(
            "Lowest score",
            format!(
                "{} on {} ({})",
                format_score(lowest),
                commit.date,
                &commit.id[..7]
            ),
        );
    }
    if file.committed() {
        fact("Peak lines", file.peak().to_string());
        html.push_str(&over_limits_row(report, health));
        html.push_str("</table>\n<div class=\"charts\">\n");
        let measures: [(&str, Measure); 2] =
            [("Lines", |m| m.lines), ("Complexity", |m| m.complexity)];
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
        html.push_str("<div><h3>Score</h3>");
        html.push_str(&chart(
            &report.commits,
            &version_points(&report.commits, file.versions, |v| v.health.as_ref()?.score),
        ));
        html.push_str("</div>\n");
        html.push_str("</div>\n");
    } else {
        fact("History", "Not committed yet".to_string());
        html.push_str("</table>\n");
    }
    if !file.dupes.is_empty() {
        html.push_str(&dupes_table(report, file.dupes.iter().copied(), links));
    }
    page(&format!("{path} · {name} · workbench"), &html)
}

fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
:root {{
  color-scheme: light dark;
  --bg: #fcfcfb; --text: #0b0b0b; --muted: #5f5e58; --grid: #e1e0d9; --axis: #c3c2b7; --line: #2a78d6;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --bg: #1a1a19; --text: #f0efec; --muted: #c3c2b7; --grid: #2c2c2a; --axis: #383835; --line: #3987e5;
  }}
}}
body {{ background: var(--bg); color: var(--text); font: 14px/1.4 system-ui, sans-serif; max-width: 840px; margin: 2rem auto; padding: 0 16px; }}
h2 {{ font-size: 1.1rem; margin: 2.5rem 0 0.5rem; }}
h3 {{ font-size: 0.9rem; font-weight: 500; margin: 0 0 0.25rem; }}
.meta, svg text {{ color: var(--muted); fill: var(--muted); }}
a {{ color: inherit; text-decoration-color: var(--axis); }}
.charts {{ display: grid; grid-template-columns: 1fr 1fr; gap: 1rem 1.5rem; }}
@media (max-width: 600px) {{ .charts {{ grid-template-columns: 1fr; }} }}
table {{ border-collapse: collapse; margin: 0 0 1.25rem; font-size: 0.85rem; width: 100%; }}
td, th {{ padding: 0.2rem 0; border-bottom: 1px solid var(--grid); overflow-wrap: anywhere; }}
th {{ text-align: left; font-weight: 500; }}
tr:has(+ tr.code) td {{ border-bottom: none; }}
summary {{ cursor: pointer; color: var(--muted); }}
pre {{ overflow-x: auto; background: var(--grid); padding: 0.5rem 0.75rem; border-radius: 4px; margin: 0.25rem 0; font-size: 0.8rem; line-height: 1.35; }}
.copies p {{ margin: 0.5rem 0 0; }}
.pair {{ display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; }}
.pair > div {{ min-width: 0; }}
.pair pre {{ white-space: pre-wrap; overflow-wrap: anywhere; }}
@media (max-width: 700px) {{ .pair {{ grid-template-columns: 1fr; }} }}
.num {{ text-align: right; padding-left: 1rem; font-variant-numeric: tabular-nums; color: var(--muted); white-space: nowrap; }}
svg {{ width: 100%; height: auto; }}
svg text {{ font-size: 12px; }}
.grid {{ stroke: var(--grid); }}
.axis {{ stroke: var(--axis); }}
path {{ fill: none; stroke: var(--line); stroke-width: 2; stroke-linejoin: round; }}
.tabs {{ display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.25rem 1.25rem; border-bottom: 1px solid var(--grid); margin: 1.5rem 0 0; }}
.tabs input {{ position: absolute; opacity: 0; pointer-events: none; }}
.tabs label {{ cursor: pointer; padding: 0.4rem 0; color: var(--muted); border-bottom: 2px solid transparent; margin-bottom: -1px; }}
.tabs input:checked + label {{ color: var(--text); border-bottom-color: var(--line); }}
.tabs input:focus-visible + label {{ outline: 2px solid var(--line); outline-offset: 2px; }}
.tab-group {{ font-size: 0.75rem; text-transform: uppercase; letter-spacing: 0.05em; color: var(--muted); margin-left: 0.75rem; padding-left: 1.25rem; border-left: 1px solid var(--grid); }}
.count {{ font-size: 0.75rem; font-variant-numeric: tabular-nums; }}
.panel {{ display: none; padding-top: 1rem; }}
.panel > h2:first-child {{ margin-top: 0.5rem; }}
code {{ font-size: 0.8rem; }}
</style>
</head>
<body>
{body}</body>
</html>
"#
    )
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

fn trends_panel(report: &Report, links: &Links) -> String {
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

fn causes(causes: &[Cause], changes: bool) -> String {
    scores::describe(causes, changes)
        .iter()
        .map(|line| escape(line))
        .collect::<Vec<_>>()
        .join("<br>")
}

fn dupes_table<'a>(
    report: &Report,
    groups: impl IntoIterator<Item = &'a Group>,
    links: &Links,
) -> String {
    let mut html = String::from("<h3>Duplicated code</h3>\n<table>\n");
    html.push_str(
        "<tr><th>Copies</th><th class=\"num\">Lines</th><th class=\"num\">Duplicated</th></tr>\n",
    );
    for group in groups {
        let copies = copy_links(&group.copies, links);
        let fix = fix_line(&group.partial_fixes);
        let _ = writeln!(
            html,
            "<tr><td>{}{fix}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            copies.join("<br>"),
            group.lines(),
            group.duplicated_lines()
        );
        let snippets = report.snippets(group);
        if !snippets.is_empty() {
            let pair = if snippets.len() == 2 { " pair" } else { "" };
            let _ = write!(
                html,
                "<tr class=\"code\"><td colspan=\"3\"><details><summary>Show code</summary><div class=\"copies{pair}\">"
            );
            for (copy, code) in group.copies.iter().zip(snippets) {
                let _ = write!(
                    html,
                    "<div><p class=\"meta\">{}:{}-{}</p><pre><code>{}</code></pre></div>",
                    escape(&copy.path.to_string_lossy()),
                    copy.lines.start(),
                    copy.lines.end(),
                    escape(code)
                );
            }
            html.push_str("</div>");
            if group.copies.len() > snippets.len() {
                let _ = write!(
                    html,
                    "<p class=\"meta\">+{} more copies with the same structure.</p>",
                    group.copies.len() - snippets.len()
                );
            }
            html.push_str("</details></td></tr>\n");
        }
    }
    html.push_str("</table>\n");
    html
}

/// Chart points for one of a file's measures, drawn as if it were plotted at every
/// commit, but with points only either side of each change to keep pages small.
/// The readings costing a file points now, as a fact row, if any are.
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

/// `points` are commit times with a value, or `None` for a gap in the line.
fn chart(commits: &[Commit], points: &[(i64, Option<f64>)]) -> String {
    let plot_width = WIDTH - LEFT - RIGHT;
    let plot_height = HEIGHT - TOP - BOTTOM;
    let start = commits.first().map_or(0, |c| c.time);
    let span = commits.last().map_or(0, |c| c.time) - start;
    let x = |time: i64| {
        if span == 0 {
            LEFT
        } else {
            LEFT + (time - start) as f64 / span as f64 * plot_width
        }
    };
    let max = points
        .iter()
        .filter_map(|(_, value)| *value)
        .fold(0.0, f64::max);
    let y = |value: f64| TOP + plot_height - value / max.max(1.0) * plot_height;

    let mut svg = String::new();
    let _ = writeln!(svg, r#"<svg viewBox="0 0 {WIDTH} {HEIGHT}" role="img">"#);
    let _ = writeln!(
        svg,
        r#"<line class="grid" x1="{LEFT}" x2="{}" y1="{TOP}" y2="{TOP}"/>"#,
        WIDTH - RIGHT
    );
    let _ = writeln!(
        svg,
        r#"<line class="axis" x1="{LEFT}" x2="{}" y1="{base}" y2="{base}"/>"#,
        WIDTH - RIGHT,
        base = TOP + plot_height
    );
    let _ = writeln!(
        svg,
        r#"<text x="{}" y="{}" text-anchor="end">{}</text>"#,
        LEFT - 6.0,
        TOP + 4.0,
        format_value(max)
    );
    let _ = writeln!(
        svg,
        r#"<text x="{}" y="{}" text-anchor="end">0</text>"#,
        LEFT - 6.0,
        TOP + plot_height + 4.0
    );
    if let (Some(first), Some(last)) = (commits.first(), commits.last()) {
        let _ = writeln!(
            svg,
            r#"<text x="{LEFT}" y="{HEIGHT}">{}</text><text x="{}" y="{HEIGHT}" text-anchor="end">{}</text>"#,
            first.date,
            WIDTH - RIGHT,
            last.date
        );
    }

    let mut d = String::new();
    let mut gap = true;
    for &(time, value) in points {
        match value {
            Some(value) => {
                let command = if gap { 'M' } else { 'L' };
                let _ = write!(d, "{command}{:.1} {:.1}", x(time), y(value));
                gap = false;
            }
            None => gap = true,
        }
    }
    let _ = writeln!(svg, r#"<path d="{d}"/>"#);
    svg.push_str("</svg>\n");
    svg
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Percent-encodes everything but unreserved characters and `/`, so any path
/// is a valid relative URL and safe inside an attribute.
fn url_path(path: &str) -> String {
    let mut url = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            url.push(byte as char);
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}
