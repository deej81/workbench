use std::fmt::Write as _;
use std::path::Path;

use crate::report::{Report, TOP_FINDINGS};
use crate::tools::coupling;
use crate::tools::dupes::{self, Group, Namesakes};
use crate::tools::layout;
use crate::tools::reviewed::Review;

// Enough to see the pattern and where to start; the HTML report lists them all.
const MAX_FILES_PER_GROUP: usize = 5;
/// What the numbers in each line `coupling` writes are.
pub const COUPLING_KEY: &str = "(commits together, and their share of the less-changed side's; a directory stands for the files listed with it, each with its commits together)";

pub(super) fn tool_findings(text: &mut String, report: &Report) {
    text.push_str("\n## Tool findings\n");
    let groups_cut = (report.groups.len() > TOP_FINDINGS).then(|| {
        format!(
            "{TOP_FINDINGS} of {} groups, {} duplicated lines; workbench dupes lists all",
            report.groups.len(),
            report.duplicated_lines()
        )
    });
    dupes(text, report.groups.iter().take(TOP_FINDINGS), groups_cut);
    namesakes(text, &report.namesakes);
    if !report.groups.is_empty() || !report.namesakes.is_empty() {
        let _ = writeln!(text, "\n{}", dupes::SCOPE);
    }
    if report.layout.iter().any(layout::Group::has_findings) {
        text.push_str("\n### Layout: siblings laid out differently\n");
        layout(text, &report.layout);
    }
    coupling_section(text, report);
    let status = report.status();
    if status.tool_findings == 0 {
        text.push_str("None.\n");
    }
}

/// Each sibling group with something laid out differently, and what it is.
pub fn layout(text: &mut String, groups: &[layout::Group]) {
    for group in groups.iter().filter(|g| g.has_findings()) {
        let _ = writeln!(
            text,
            "{} ({} roles shared by all)",
            group.siblings.join(", "),
            group.shared_roles
        );
        for gap in &group.gaps {
            let _ = writeln!(
                text,
                "- {}  missing for {}, like {}  {}",
                gap.role,
                gap.missing.join(", "),
                gap.example.display(),
                gap.review.id()
            );
            previously(text, &gap.review);
        }
        for scattered in &group.scattered {
            let places: Vec<String> = scattered
                .places
                .iter()
                .map(|(role, siblings)| format!("{role} for {}", siblings.join(", ")))
                .collect();
            let _ = writeln!(
                text,
                "- {} in a different place per sibling: {}  {}",
                scattered.kind,
                places.join("; "),
                scattered.review.id()
            );
            previously(text, &scattered.review);
        }
    }
}

fn coupling_section(text: &mut String, report: &Report) {
    if report.coupling.is_empty() {
        return;
    }
    let days = report.hotspot_config.window_days;
    let _ = writeln!(
        text,
        "\n### Coupling: files apart that changed together in the last {days} days\n{COUPLING_KEY}"
    );
    let shown = report.coupling.len().min(TOP_FINDINGS);
    coupling(text, &report.coupling[..shown]);
    if report.coupling.len() > shown {
        let _ = writeln!(
            text,
            "{shown} of {} pairs; workbench coupling lists all",
            report.coupling.len()
        );
    }
}

/// Each pair of places apart that keep changing together.
pub fn coupling(text: &mut String, pairs: &[coupling::Pair]) {
    for pair in pairs {
        let [a, b] = &pair.paths;
        let _ = writeln!(
            text,
            "- {} ({} commits) and {} ({}{}): {} together, {}%  {}",
            a.display(),
            pair.changes[0],
            b.display(),
            pair.changes[1],
            pair.siblings_shown(|_, name| name.to_string()),
            pair.shared,
            pair.percent(),
            pair.review.id()
        );
        previously(text, &pair.review);
    }
}

/// Why a finding reported again was reviewed before.
fn previously(text: &mut String, review: &Review) {
    if let Some(line) = &review.previously {
        let _ = writeln!(text, "  {line}");
    }
}

/// `cut` says how many groups were left out, if any were.
pub(super) fn dupes<'a>(
    text: &mut String,
    groups: impl IntoIterator<Item = &'a Group>,
    cut: Option<String>,
) {
    let mut groups = groups.into_iter().peekable();
    if groups.peek().is_none() {
        return;
    }
    text.push_str("\n### Duplicated code: lines × copies\n");
    for group in groups {
        let _ = writeln!(
            text,
            "- {} × {}: {}  {}",
            group.lines(),
            group.copies.len(),
            copy_files(group).join(", "),
            group.review.id()
        );
        let _ = writeln!(
            text,
            "  {}",
            dupes::describe_differences(&group.differences)
        );
        if let Some(line) = dupes::describe_partial_fixes(&group.partial_fixes) {
            let _ = writeln!(text, "  {line}");
        }
        previously(text, &group.review);
    }
    if let Some(cut) = cut {
        let _ = writeln!(text, "{cut}");
    }
}

fn copy_files(group: &Group) -> Vec<String> {
    // Copies in the same file share one path, which is where most of the
    // tokens go in big groups.
    let mut ranges: Vec<(&Path, Vec<String>)> = Vec::new();
    for copy in &group.copies {
        let range = format!("{}-{}", copy.lines.start(), copy.lines.end());
        match ranges.iter_mut().find(|(path, _)| *path == copy.path) {
            Some((_, file_ranges)) => file_ranges.push(range),
            None => ranges.push((&copy.path, vec![range])),
        }
    }
    let mut files: Vec<String> = ranges
        .iter()
        .take(MAX_FILES_PER_GROUP)
        .map(|(path, file_ranges)| format!("{}:{}", path.display(), file_ranges.join(",")))
        .collect();
    if ranges.len() > MAX_FILES_PER_GROUP {
        files.push(format!(
            "+{} more files",
            ranges.len() - MAX_FILES_PER_GROUP
        ));
    }
    files
}

/// Each name's copies, with versions that differ in structure split by `|`.
fn namesakes(text: &mut String, namesakes: &[Namesakes]) {
    if namesakes.is_empty() {
        return;
    }
    text.push_str(
        "\n### Same name: private functions in several files, alike enough to be copies\n",
    );
    for namesake in namesakes.iter().take(TOP_FINDINGS) {
        let _ = writeln!(
            text,
            "- {}: {}  {}",
            namesake.name,
            namesake_copies(namesake),
            namesake.review.id()
        );
        let _ = writeln!(text, "  {}", namesake.describe());
        if let Some(line) = dupes::describe_partial_fixes(&namesake.partial_fixes) {
            let _ = writeln!(text, "  {line}");
        }
        previously(text, &namesake.review);
    }
    if namesakes.len() > TOP_FINDINGS {
        let _ = writeln!(
            text,
            "{TOP_FINDINGS} of {} names; workbench dupes lists all",
            namesakes.len()
        );
    }
}

/// The first few copies, with versions that differ in structure split by `|`.
fn namesake_copies(namesake: &Namesakes) -> String {
    let mut shown = 0;
    let mut versions: Vec<String> = Vec::new();
    for copies in &namesake.versions {
        let copies: Vec<String> = copies
            .iter()
            .take(MAX_FILES_PER_GROUP - shown)
            .map(|copy| {
                let (start, end) = (copy.lines.start(), copy.lines.end());
                format!("{}:{start}-{end}", copy.path.display())
            })
            .collect();
        shown += copies.len();
        if !copies.is_empty() {
            versions.push(copies.join(", "));
        }
    }
    let mut line = versions.join(" | ");
    if namesake.copies() > shown {
        let _ = write!(line, ", +{} more", namesake.copies() - shown);
    }
    line
}
