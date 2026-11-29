use std::fmt::Write as _;

use super::{escape, review_id, shown_of, Links};
use crate::report::{Report, SHOWN_FINDINGS};
use crate::tools::dupes::{self, Group, Location, Namesakes, PartialFix};

pub(super) fn duplication_panel(report: &Report, links: &Links) -> String {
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
            "<tr><td><code>{}</code>{}</td><td>{}<p class=\"meta\">{}</p>{}</td></tr>",
            escape(&namesake.name),
            review_id(&namesake.review),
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

pub(super) fn dupes_table<'a>(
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
            "<tr><td>{}{}{fix}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            copies.join("<br>"),
            review_id(&group.review),
            group.lines(),
            group.duplicated_lines()
        );
        html.push_str(&code_row(report, group));
    }
    html.push_str("</table>\n");
    html
}

fn code_row(report: &Report, group: &Group) -> String {
    let snippets = report.snippets(group);
    if snippets.is_empty() {
        return String::new();
    }
    let pair = if snippets.len() == 2 { " pair" } else { "" };
    let mut html = format!(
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
    html
}
