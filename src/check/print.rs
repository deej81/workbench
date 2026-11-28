// What `workbench check` prints, and its exit code.

use std::path::Path;
use std::process::ExitCode;

use super::{Dupe, FileHealth, Finding, Found, Level};
use crate::config;
use crate::report;
use crate::tools::coupling;
use crate::tools::dupes;
use crate::tools::layout;
use crate::tools::reviewed::Record;

pub fn print(root: &Path, base: &str) -> ExitCode {
    let found = match super::introduced(root, base) {
        Ok(found) => found,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::from(2);
        }
    };
    let problems = found.failures();
    if problems == 0 {
        println!("No problems introduced since {base}.");
    } else {
        let plural = if problems == 1 { "" } else { "s" };
        println!("{problems} problem{plural} introduced since {base}");
    }
    print_found(&found)
}

/// What `workbench validate` prints: everything at `lowest` or above now,
/// whether or not anything changed it.
pub fn print_validate(root: &Path, lowest: Level) -> ExitCode {
    let found = match super::current(root, lowest) {
        Ok(found) => found,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::from(2);
        }
    };
    let (failures, warnings) = (found.failures(), found.warnings());
    let plural = |n| if n == 1 { "" } else { "s" };
    match (lowest, failures, warnings) {
        (Level::Fail, 0, _) => println!("No failures."),
        (Level::Warn, 0, 0) => println!("No failures or warnings."),
        (Level::Fail, _, _) => println!("{failures} failure{}", plural(failures)),
        (Level::Warn, _, _) => println!(
            "{failures} failure{}, {warnings} warning{}",
            plural(failures),
            plural(warnings)
        ),
    }
    print_found(&found)
}

/// Failures, then warnings: the measures', then each tool's. Only failures
/// fail.
fn print_found(found: &Found) -> ExitCode {
    let failed = |finding: &Finding| finding.level == Level::Fail;
    for file in found
        .health
        .iter()
        .filter(|file| file.findings.iter().any(failed))
    {
        print_failing(file);
    }
    print_warnings(&found.health);
    found.dupes.iter().for_each(print_dupe);
    found.namesakes.iter().for_each(print_namesake);
    print_layout(&found.layout);
    print_coupling(&found.coupling);
    found.stale.iter().for_each(print_stale);
    if found.failures() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_warnings(health: &[FileHealth]) {
    for file in health {
        for finding in file.findings.iter().filter(|f| f.level == Level::Warn) {
            let (label, _, _) = describe(finding);
            println!();
            println!("Warning: {}", label.to_lowercase());
            print_finding(&file.path, finding, "  ");
        }
    }
}

/// Copies are labelled new and existing only where some changed.
fn print_dupe(dupe: &Dupe) {
    println!();
    println!("Warning: possible duplicate  {}", dupe.review.id());
    let labelled = [("new", &dupe.new), ("existing", &dupe.existing)];
    for (label, copies) in labelled {
        for copy in copies {
            let at = format!(
                "{}:{}-{}",
                copy.path.display(),
                copy.lines.start(),
                copy.lines.end()
            );
            if dupe.new.is_empty() {
                println!("  {at}");
            } else {
                println!("  {label:<9} {at}");
            }
        }
    }
    println!("  {}", dupes::describe_differences(&dupe.differences));
    if let Some(line) = &dupe.review.previously {
        println!("  {line}");
    }
    if dupe.new.is_empty() || dupe.existing.is_empty() {
        println!("  These match in structure, which doesn't make them copies. If a fix to one would need to reach the others, extract one shared version; if not, leave them.");
    } else {
        println!("  These match in structure, which doesn't make them copies. If a fix to one would need to reach the other, reuse the existing code or extract a shared version; if not, leave them.");
    }
}

fn print_namesake(namesake: &dupes::Namesakes) {
    println!();
    println!(
        "Warning: possible duplicate  {}  {}",
        namesake.name,
        namesake.review.id()
    );
    for line in namesake.describe_copies() {
        println!("  {line}");
    }
    println!("  {}", namesake.describe());
    if let Some(line) = dupes::describe_partial_fixes(&namesake.partial_fixes) {
        println!("  {line}");
    }
    if let Some(line) = &namesake.review.previously {
        println!("  {line}");
    }
    println!("  These private functions share a name, which doesn't make them copies. If a fix to one would need to reach the others, extract one shared version; if not, leave them.");
}

fn print_layout(groups: &[layout::Group]) {
    let mut text = String::new();
    report::text::layout(&mut text, groups);
    if text.is_empty() {
        return;
    }
    println!();
    println!("Warning: possible layout mismatch");
    for line in text.lines() {
        println!("  {line}");
    }
    println!("  A feature lacking a file, or keeping it elsewhere, is often deliberate. If these siblings do the same job, match the others; if not, leave them.");
}

fn print_coupling(pairs: &[coupling::Pair]) {
    if pairs.is_empty() {
        return;
    }
    let mut text = String::new();
    report::text::coupling(&mut text, pairs);
    println!();
    println!("Warning: possible coupling");
    for line in text.lines() {
        println!("  {line}");
    }
    println!("  Some files are expected to change together, like a list of commands with each command. If these hold one concept that belongs together, move it into one place; if not, leave them.");
}

/// A file's failures under its health before and after, which the warnings
/// that follow leave out, to keep them short.
fn print_failing(file: &FileHealth) {
    let after = report::format_value(file.after);
    let scores = match file.before {
        Some(before) => format!("{} -> {after}", report::format_value(before)),
        None => after,
    };
    println!();
    println!("{}  health {scores}", file.path.display());
    for finding in file.findings.iter().filter(|f| f.level == Level::Fail) {
        let (label, _, advice) = describe(finding);
        println!("  {label} (fail)");
        print_finding(&file.path, finding, "    ");
        println!("    {advice}");
    }
}

/// What a finding is called, the unit of its value, and what to do about it.
/// A repo's own measures are known by their name and `about`.
fn describe(finding: &Finding) -> (&str, &str, &str) {
    match finding.measure.command {
        config::Command::BuiltIn("function-lines") => (
            "Long function",
            " lines",
            "Split it into steps that each have a name.",
        ),
        config::Command::BuiltIn("nesting-depth") => (
            "Deep nesting",
            " levels",
            "Return early, or move the inner levels into a function of their own.",
        ),
        config::Command::BuiltIn(_) => (
            "Long file",
            " lines",
            "Split it into files that each do one thing.",
        ),
        config::Command::Script(_) => (&finding.name, "", &finding.measure.about),
    }
}

fn print_finding(path: &Path, finding: &Finding, indent: &str) {
    match &finding.function {
        Some((name, lines)) => println!(
            "{indent}{}:{}-{}  {}",
            path.display(),
            lines.start(),
            lines.end(),
            name.as_deref().unwrap_or("(anonymous)")
        ),
        None => println!("{indent}{}", path.display()),
    }
    let (_, unit, _) = describe(finding);
    let (level, limit) = match finding.level {
        Level::Warn => ("warn", finding.measure.warn),
        Level::Fail => ("fail", finding.measure.fail),
    };
    let was = finding
        .was
        .map_or(String::new(), |was| format!(", was {was}"));
    println!("{indent}{}{unit} ({level} {limit}){was}", finding.value);
}

fn print_stale(record: &Record) {
    println!();
    println!("Warning: stale review");
    for line in record.describe() {
        println!("  {line}");
    }
    println!("  It matches nothing found now, so it can be removed from .workbench/reviewed.toml.");
}
