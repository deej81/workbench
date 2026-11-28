use std::fmt::Write as _;

use crate::history::Commit;
use crate::report::format_value;

const WIDTH: f64 = 400.0;
const HEIGHT: f64 = 180.0;
const LEFT: f64 = 48.0;
const RIGHT: f64 = 8.0;
const TOP: f64 = 8.0;
const BOTTOM: f64 = 24.0;
const PLOT_WIDTH: f64 = WIDTH - LEFT - RIGHT;
const PLOT_HEIGHT: f64 = HEIGHT - TOP - BOTTOM;

/// `points` are commit times with a value, or `None` for a gap in the line.
pub(super) fn chart(commits: &[Commit], points: &[(i64, Option<f64>)]) -> String {
    let start = commits.first().map_or(0, |c| c.time);
    let span = commits.last().map_or(0, |c| c.time) - start;
    let x = |time: i64| {
        if span == 0 {
            LEFT
        } else {
            LEFT + (time - start) as f64 / span as f64 * PLOT_WIDTH
        }
    };
    let max = points
        .iter()
        .filter_map(|(_, value)| *value)
        .fold(0.0, f64::max);
    let y = |value: f64| TOP + PLOT_HEIGHT - value / max.max(1.0) * PLOT_HEIGHT;

    let mut svg = String::new();
    let _ = writeln!(svg, r#"<svg viewBox="0 0 {WIDTH} {HEIGHT}" role="img">"#);
    svg.push_str(&axes(commits, max));
    let _ = writeln!(svg, r#"<path d="{}"/>"#, line(points, x, y));
    svg.push_str("</svg>\n");
    svg
}

fn axes(commits: &[Commit], max: f64) -> String {
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<line class="grid" x1="{LEFT}" x2="{}" y1="{TOP}" y2="{TOP}"/>"#,
        WIDTH - RIGHT
    );
    let _ = writeln!(
        svg,
        r#"<line class="axis" x1="{LEFT}" x2="{}" y1="{base}" y2="{base}"/>"#,
        WIDTH - RIGHT,
        base = TOP + PLOT_HEIGHT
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
        TOP + PLOT_HEIGHT + 4.0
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
    svg
}

fn line(points: &[(i64, Option<f64>)], x: impl Fn(i64) -> f64, y: impl Fn(f64) -> f64) -> String {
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
    d
}
