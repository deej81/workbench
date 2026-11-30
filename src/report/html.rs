mod chart;
mod dupes;
mod file_page;
mod findings;
mod measures;
mod overview;
mod page;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use super::debt::{self, Cause};
use super::{PluginFailure, Report, SHOWN_FINDINGS, SHOWN_PLUGIN_ERRORS};
use crate::tools::reviewed::Review;
use chart::chart;
use dupes::duplication_panel;
use file_page::render_file;
use findings::{coupling_panel, hotspots_panel, layout_panel, trends_panel};
use measures::measures_panel;
use overview::overview_panel;
use page::page;

/// Marks a pages directory as workbench's, so it can be cleared without risking
/// an unrelated directory that happens to sit beside an `--out` path.
const PAGES_MARKER: &str = ".workbench-pages";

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
    reset_pages_dir(&pages_dir)?;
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

fn reset_pages_dir(pages_dir: &Path) -> io::Result<()> {
    if pages_dir.exists() {
        if !pages_dir.join(PAGES_MARKER).exists() {
            return Err(io::Error::other(format!(
                "{} exists but wasn't created by workbench; remove it or choose another --out",
                pages_dir.display()
            )));
        }
        // Files that drop out of the report would otherwise keep unlinked pages.
        fs::remove_dir_all(pages_dir)?;
    }
    fs::create_dir_all(pages_dir)?;
    fs::write(pages_dir.join(PAGES_MARKER), "")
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

/// A tab, with its panel.
struct Tab {
    id: &'static str,
    label: &'static str,
    count: Option<usize>,
    /// A heading shown before the tab, starting a group of them.
    group: Option<&'static str>,
    panel: String,
}

impl Tab {
    fn new(id: &'static str, label: &'static str, count: Option<usize>, panel: String) -> Self {
        Tab {
            id,
            label,
            count,
            group: None,
            panel,
        }
    }

    fn starting_group(self, group: &'static str) -> Self {
        Tab {
            group: Some(group),
            ..self
        }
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

    let tabs = all_tabs(report, links);
    html.push_str(&tab_bar(&tabs));
    for Tab { id, panel, .. } in &tabs {
        let _ = writeln!(
            html,
            "<div class=\"panel\" id=\"panel-{id}\">\n{panel}</div>"
        );
    }
    page(&format!("{name} · workbench"), &html)
}

/// In the order the README introduces them: where the repo stands, debt,
/// measures, then tools, with statistics last.
fn all_tabs(report: &Report, links: &Links) -> Vec<Tab> {
    let hotspots: Vec<_> = report.listed_hotspots().collect();
    let status = report.status();
    let mut debt = hotspots_panel(&hotspots, report.hotspot_config, links);
    debt.push_str(&trends_panel(report, links));
    let mut tabs = vec![
        Tab::new("overview", "Overview", None, overview_panel(report, links)),
        Tab::new("debt", "Debt", Some(hotspots.len()), debt),
        Tab::new(
            "measures",
            "Measures",
            Some(status.failures + status.warnings),
            measures_panel(report, links),
        ),
    ];
    tabs.extend(tool_tabs(report, links));
    tabs.push(
        Tab::new("statistics", "Statistics", None, statistics_panel(report)).starting_group("Repo"),
    );
    tabs
}

fn tool_tabs(report: &Report, links: &Links) -> [Tab; 3] {
    let layout_findings = report.layout_findings();
    let duplication = with_review_note(
        report.groups.len() + report.namesakes.len(),
        duplication_panel(report, links),
    );
    [
        Tab::new(
            "duplication",
            "Duplication",
            Some(report.groups.len()),
            duplication,
        )
        .starting_group("Tool findings"),
        Tab::new(
            "layout",
            "Layout",
            Some(layout_findings),
            with_review_note(layout_findings, layout_panel(&report.layout, links)),
        ),
        Tab::new(
            "coupling",
            "Coupling",
            Some(report.coupling.len()),
            with_review_note(report.coupling.len(), coupling_panel(report, links)),
        ),
    ]
}

/// Radio buttons rather than script, so tabs work from disk too.
fn tab_bar(tabs: &[Tab]) -> String {
    let mut html = String::from("<div class=\"tabs\">\n");
    for (i, t) in tabs.iter().enumerate() {
        if let Some(group) = t.group {
            let _ = writeln!(html, "<span class=\"tab-group\">{group}</span>");
        }
        html.push_str(&tab(t.id, t.label, t.count, i == 0));
    }
    html.push_str("</div>\n<style>\n");
    for id in tabs.iter().map(|t| t.id) {
        let _ = writeln!(
            html,
            "body:has(#tab-{id}:checked) #panel-{id} {{ display: block; }}"
        );
    }
    html.push_str("</style>\n");
    html
}

/// How many versions have no debt worked out because a repo's own measure failed, and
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

/// Descriptive statistics, which no limit applies to, so they come last.
fn statistics_panel(report: &Report) -> String {
    let commits = &report.commits;
    let mut html = String::from("<p class=\"meta\">Statistics describe the repo, but aren't measures: no limit applies to them and they add no debt. Complexity is total indentation, in levels of each file's own indent width.</p>\n");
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
        html.push_str("</div>\n");
    }
    html
}

/// Says how many of `total` a capped table left out, if any.
fn shown_of(total: usize, things: &str) -> String {
    if total > SHOWN_FINDINGS {
        format!("<p class=\"meta\">{SHOWN_FINDINGS} of {total} {things}.</p>\n")
    } else {
        String::new()
    }
}

fn causes(causes: &[Cause], changes: bool) -> String {
    debt::describe(causes, changes)
        .iter()
        .map(|line| escape(line))
        .collect::<Vec<_>>()
        .join("<br>")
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

/// A finding's id, to pass to `workbench review`.
fn review_id(review: &Review) -> String {
    format!(" <code class=\"meta\">{}</code>", escape(&review.id()))
}

/// How to review a finding, shown above each tool's findings.
const REVIEW_NOTE: &str = "<p class=\"meta\">A finding is a prompt, not a verdict. Once you've judged one fine, <code>workbench review &lt;id&gt; --reason \"...\"</code> leaves it out until its code changes.</p>\n";

/// `panel` with the review note above it, where it has findings.
fn with_review_note(count: usize, panel: String) -> String {
    if count == 0 {
        panel
    } else {
        format!("{REVIEW_NOTE}{panel}")
    }
}
