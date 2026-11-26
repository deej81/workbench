use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::dupes::{self, Group};
use crate::history::{self, Commit, History};
use crate::language;
use crate::stats::{self, Summary};

const WIDTH: f64 = 400.0;
const HEIGHT: f64 = 180.0;
const LEFT: f64 = 48.0;
const RIGHT: f64 = 8.0;
const TOP: f64 = 8.0;
const BOTTOM: f64 = 24.0;
const TOP_FILES: usize = 5;
// Measured back from the HEAD commit rather than now, so the fixture reports
// don't change as time passes.
const CHANGE_WINDOW_DAYS: i64 = 90;

type Metric = fn(&Summary) -> f64;

#[derive(Clone)]
struct Hotspot {
    path: PathBuf,
    lines: usize,
    changes: usize,
}

impl Hotspot {
    // Lines stand in for complexity until code is parsed.
    fn score(&self) -> usize {
        self.lines * self.changes
    }
}

struct Section<'a> {
    name: &'static str,
    points: Vec<Option<Summary>>,
    top: Vec<Hotspot>,
    dupes: Vec<&'a Group>,
}

impl Section<'_> {
    fn files_at_head(&self) -> usize {
        self.points
            .last()
            .and_then(Option::as_ref)
            .map_or(0, |s| s.files)
    }
}

pub fn write(root: &Path, out: &Path) -> io::Result<()> {
    let commits = history::commits(root)?;
    let head_time = commits.last().map_or(0, |c| c.time);
    let mut history = History::open(root, head_time - CHANGE_WINDOW_DAYS * 24 * 60 * 60)?;
    let mut overall = Vec::with_capacity(commits.len());
    let mut by_language: Vec<Vec<Option<Summary>>> =
        language::ALL.iter().map(|_| Vec::new()).collect();
    let mut head = Vec::new();
    for commit in &commits {
        let files = history.file_lengths(commit)?;
        overall.push(Summary::new(files.iter().map(|(_, len)| *len).collect()));
        for (points, summary) in by_language.iter_mut().zip(stats::by_language(&files)) {
            points.push(summary);
        }
        head = files;
    }
    let mut hotspots: Vec<Hotspot> = head
        .into_iter()
        .filter_map(|(path, lines)| {
            let changes = *history.changes().get(&path)?;
            Some(Hotspot {
                path,
                lines,
                changes,
            })
        })
        .collect();
    // Ties are broken by path so the order is deterministic.
    hotspots.sort_by(|a, b| b.score().cmp(&a.score()).then(a.path.cmp(&b.path)));
    // Duplicates come from the working tree rather than HEAD, because parsing
    // reuses the same walk as `workbench dupes`.
    let groups = dupes::find(root);
    let group_language = |group: &Group| {
        group
            .copies
            .first()
            .and_then(|copy| language::for_path(&copy.path))
            .map(|l| l.name())
    };

    let mut languages: Vec<Section> = language::ALL
        .iter()
        .zip(by_language)
        .filter(|(_, points)| points.iter().any(Option::is_some))
        .map(|(lang, points)| Section {
            name: lang.name(),
            points,
            top: hotspots
                .iter()
                .filter(|h| language::for_path(&h.path).is_some_and(|l| l.name() == lang.name()))
                .take(TOP_FILES)
                .cloned()
                .collect(),
            dupes: groups
                .iter()
                .filter(|g| group_language(g) == Some(lang.name()))
                .take(TOP_FILES)
                .collect(),
        })
        .collect();
    languages.sort_by_key(|s| std::cmp::Reverse(s.files_at_head()));
    hotspots.truncate(TOP_FILES);
    let mut sections = vec![Section {
        name: "All files",
        points: overall,
        top: hotspots,
        dupes: groups.iter().take(TOP_FILES).collect(),
    }];
    sections.extend(languages);

    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    fs::write(out, render(&name, &commits, &sections))
}

fn render(name: &str, commits: &[Commit], sections: &[Section]) -> String {
    let mut html = String::new();
    let name = escape(name);
    let _ = write!(
        html,
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · workbench</title>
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
.charts {{ display: grid; grid-template-columns: 1fr 1fr; gap: 1rem 1.5rem; }}
@media (max-width: 600px) {{ .charts {{ grid-template-columns: 1fr; }} }}
table {{ border-collapse: collapse; margin: 0 0 1.25rem; font-size: 0.85rem; width: 100%; }}
td, th {{ padding: 0.2rem 0; border-bottom: 1px solid var(--grid); overflow-wrap: anywhere; }}
th {{ text-align: left; font-weight: 500; }}
.num {{ text-align: right; padding-left: 1rem; font-variant-numeric: tabular-nums; color: var(--muted); white-space: nowrap; }}
svg {{ width: 100%; height: auto; }}
svg text {{ font-size: 12px; }}
.grid {{ stroke: var(--grid); }}
.axis {{ stroke: var(--axis); }}
path {{ fill: none; stroke: var(--line); stroke-width: 2; stroke-linejoin: round; }}
</style>
</head>
<body>
<h1>{name}</h1>
"#
    );
    if let (Some(first), Some(last)) = (commits.first(), commits.last()) {
        let _ = writeln!(
            html,
            r#"<p class="meta">{} commits, {} to {}</p>"#,
            commits.len(),
            first.date,
            last.date
        );
    }

    let metrics: [(&str, Metric); 4] = [
        ("Files", |s| s.files as f64),
        ("Median file length (lines)", |s| s.median),
        ("Mean file length (lines)", |s| s.mean),
        ("Longest file (lines)", |s| s.max as f64),
    ];
    for section in sections {
        let _ = writeln!(html, "<h2>{}</h2>", section.name);
        if !section.top.is_empty() {
            let _ = writeln!(
                html,
                "<h3>Hotspots (lines × changes in the last {CHANGE_WINDOW_DAYS} days, since any rewrite)</h3>\n<table>"
            );
            html.push_str("<tr><th>File</th><th class=\"num\">Lines</th><th class=\"num\">Changes</th><th class=\"num\">Score</th></tr>\n");
            for hotspot in &section.top {
                let _ = writeln!(
                    html,
                    "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                    escape(&hotspot.path.to_string_lossy()),
                    hotspot.lines,
                    hotspot.changes,
                    hotspot.score()
                );
            }
            html.push_str("</table>\n");
        }
        if !section.dupes.is_empty() {
            html.push_str("<h3>Duplicated code</h3>\n<table>\n");
            html.push_str("<tr><th>Copies</th><th class=\"num\">Lines</th><th class=\"num\">Duplicated</th></tr>\n");
            for group in &section.dupes {
                let copies: Vec<String> = group
                    .copies
                    .iter()
                    .map(|copy| {
                        format!(
                            "{}:{}-{}",
                            escape(&copy.path.to_string_lossy()),
                            copy.lines.start(),
                            copy.lines.end()
                        )
                    })
                    .collect();
                let _ = writeln!(
                    html,
                    "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                    copies.join("<br>"),
                    group.lines(),
                    group.duplicated_lines()
                );
            }
            html.push_str("</table>\n");
        }
        html.push_str("<div class=\"charts\">\n");
        for (title, metric) in metrics {
            let _ = writeln!(html, "<div><h3>{title}</h3>");
            html.push_str(&chart(commits, &section.points, metric));
            html.push_str("</div>\n");
        }
        html.push_str("</div>\n");
    }
    html.push_str("</body>\n</html>\n");
    html
}

fn chart(commits: &[Commit], points: &[Option<Summary>], metric: Metric) -> String {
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
    let max = points.iter().flatten().map(metric).fold(0.0, f64::max);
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
    for (commit, point) in commits.iter().zip(points) {
        match point {
            Some(summary) => {
                let command = if gap { 'M' } else { 'L' };
                let _ = write!(
                    d,
                    "{command}{:.1} {:.1}",
                    x(commit.time),
                    y(metric(summary))
                );
                gap = false;
            }
            None => gap = true,
        }
    }
    let _ = writeln!(svg, r#"<path d="{d}"/>"#);
    svg.push_str("</svg>\n");
    svg
}

fn format_value(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value}")
    } else {
        format!("{value:.1}")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
