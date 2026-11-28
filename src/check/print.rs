// What `workbench check` prints, and its exit code.

use std::path::Path;
use std::process::ExitCode;

use super::{Dupe, FileHealth, Finding, Level};
use crate::config;
use crate::dupes;
use crate::report;

pub fn print(root: &Path, base: &str) -> ExitCode {
    let checked = super::introduced_dupes(root, base)
        .and_then(|dupes| Ok((dupes, super::health(root, base)?)));
    let (dupes, health) = match checked {
        Ok(checked) => checked,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::from(2);
        }
    };
    let failed = |finding: &&Finding| finding.level == Level::Fail;
    let problems = dupes.len()
        + health
            .iter()
            .flat_map(|file| file.findings.iter().filter(failed))
            .count();
    if problems == 0 {
        println!("No problems introduced since {base}.");
    } else {
        let plural = if problems == 1 { "" } else { "s" };
        println!("{problems} problem{plural} introduced since {base}");
    }
    dupes.iter().for_each(print_dupe);
    for file in health
        .iter()
        .filter(|file| file.findings.iter().any(|f| failed(&f)))
    {
        print_failing(file);
    }
    print_warnings(&health);
    if problems == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What `workbench validate` prints: every value at `lowest` or above now,
/// whether or not anything changed it. Like check, only failures fail it.
pub fn print_over_limits(root: &Path, lowest: Level) -> ExitCode {
    let files = match super::over_limits(root, lowest) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::from(2);
        }
    };
    let count = |level| {
        files
            .iter()
            .flat_map(|file| &file.findings)
            .filter(|f| f.level == level)
            .count()
    };
    let (failures, warnings) = (count(Level::Fail), count(Level::Warn));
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
    files
        .iter()
        .filter(|file| file.findings.iter().any(|f| f.level == Level::Fail))
        .for_each(print_failing);
    print_warnings(&files);
    if failures == 0 {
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
fn print_dupe(dupe: &Dupe) {
    println!();
    println!("Duplicated code");
    for (label, copies) in [("new", &dupe.new), ("existing", &dupe.existing)] {
        for copy in copies {
            println!(
                "  {label:<9} {}:{}-{}",
                copy.path.display(),
                copy.lines.start(),
                copy.lines.end()
            );
        }
    }
    println!("  {}", dupes::describe_differences(&dupe.differences));
    if dupe.existing.is_empty() {
        println!("  Extract one shared version instead of repeating the code.");
    } else {
        println!("  Reuse the existing code, or extract it so both can share it.");
    }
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
