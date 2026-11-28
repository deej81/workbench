use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use help::{help, PRIMER};
use measures::stats::{self, Summary};
use measures::{built_in, plugins};
use tools::reviewed::{self, Review, Reviewed};
use tools::{coupling, dupes, layout};

mod check;
mod config;
mod files;
mod git;
mod help;
mod init;
mod language;
mod measures;
mod report;
mod tools;

const LONGEST_FILES: usize = 5;

fn main() -> ExitCode {
    // Rust ignores SIGPIPE, so writing to a closed pipe (e.g. `workbench | head`)
    // panics. Restoring the default makes workbench exit quietly like other CLIs.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args: Vec<String> = env::args().skip(1).collect();
    // Handled before finding the repo, so installs can be checked from anywhere.
    if matches!(args.as_slice(), [a] if a == "version" || a == "--version") {
        println!(
            "workbench {} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("WORKBENCH_REV")
        );
        return ExitCode::SUCCESS;
    }
    let cwd = env::current_dir().expect("current directory is not accessible");
    let Some(root) = find_repo_root(&cwd) else {
        eprintln!("workbench: not inside a git repository");
        return ExitCode::FAILURE;
    };

    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&root, &cwd, &args)
}

fn run(root: &Path, cwd: &Path, args: &[&str]) -> ExitCode {
    match args {
        [] => print_summary(root),
        ["help" | "--help" | "-h"] => {
            print!("{PRIMER}");
            ExitCode::SUCCESS
        }
        [command, "--help" | "-h"] if help(command).is_some() => {
            print!("{}", help(command).unwrap_or_default());
            ExitCode::SUCCESS
        }
        ["init"] => run_init(root, false),
        ["init", "--skill"] => run_init(root, true),
        ["report"] => write_report(root, &root.join(".workbench").join("report.html")),
        ["report", "--out", out] => write_report(root, Path::new(out)),
        ["report", "--text"] => print_report(root),
        ["file", path] => print_file(root, cwd, path),
        ["measure", name, path] => print_measure(root, cwd, name, path),
        ["validate"] => check::print_validate(root, check::Level::Fail),
        ["validate", "--warn"] => check::print_validate(root, check::Level::Warn),
        ["dupes"] => print_dupes(root),
        ["layout"] => print_layout(root),
        ["coupling"] => print_coupling(root),
        ["review", id, "--reason", reason] => run_review(root, id, reason),
        ["trust"] => run_trust(root),
        ["check"] => check::print(root, "HEAD"),
        ["check", "--base", base] => check::print(root, base),
        // 1 means problems were found, so a usage error mustn't look like one.
        ["check", ..] => {
            eprint!("{PRIMER}");
            ExitCode::from(2)
        }
        _ => {
            eprint!("{PRIMER}");
            ExitCode::FAILURE
        }
    }
}

fn print_summary(root: &Path) -> ExitCode {
    println!("{PRIMER}");
    let mut files = match built_in::file_measures(root) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    built_in::sort_longest_first(&mut files);
    let measures: Vec<built_in::Measures> = files.iter().map(|(_, measures)| *measures).collect();
    let Some(summary) = Summary::new(&measures) else {
        println!("No files found.");
        return ExitCode::SUCCESS;
    };

    println!("File length ({} files)", summary.files);
    println!("  median  {}", summary.lines.median);
    println!("  mean    {:.1}", summary.lines.mean);
    println!("  max     {}", summary.lines.max);
    println!();
    println!("Longest files");
    for (path, measures) in files.iter().take(LONGEST_FILES) {
        println!("  {:>6}  {}", measures.lines, path.display());
    }

    print_by_language(&files);

    ExitCode::SUCCESS
}

fn print_by_language(files: &[(PathBuf, built_in::Measures)]) {
    let mut printed_header = false;
    for (lang, summary) in language::ALL.iter().zip(stats::by_language(files)) {
        let Some(summary) = summary else {
            continue;
        };
        if !printed_header {
            println!();
            println!("By language          files  median     mean    max");
            printed_header = true;
        }
        println!(
            "  {:<18}{:>5}{:>8}{:>9.1}{:>7}",
            lang.name(),
            summary.files,
            summary.lines.median,
            summary.lines.mean,
            summary.lines.max
        );
    }
}

fn print_dupes(root: &Path) -> ExitCode {
    let found = match dupes::find(root).and_then(|mut found| {
        found.drop_reviewed(root, &Reviewed::load(root)?)?;
        found.add_history(root)?;
        Ok(found)
    }) {
        Ok(found) => found,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    if found.groups.is_empty() && found.namesakes.is_empty() {
        println!("No duplicated code found.");
        return ExitCode::SUCCESS;
    }
    if !found.groups.is_empty() {
        print_groups(&found.groups);
    }
    if !found.namesakes.is_empty() {
        if !found.groups.is_empty() {
            println!();
        }
        print_namesakes(&found.namesakes);
    }
    println!();
    println!("{}", dupes::SCOPE);
    ExitCode::SUCCESS
}

fn print_groups(groups: &[dupes::Group]) {
    let total: usize = groups.iter().map(dupes::Group::duplicated_lines).sum();
    println!(
        "Duplicated code ({} groups, {} duplicated lines)",
        groups.len(),
        total
    );
    for group in groups {
        println!();
        println!(
            "  {} duplicated lines ({} lines × {} copies)  {}",
            group.duplicated_lines(),
            group.lines(),
            group.copies.len(),
            group.review.id()
        );
        for copy in &group.copies {
            println!(
                "    {}:{}-{}",
                copy.path.display(),
                copy.lines.start(),
                copy.lines.end()
            );
        }
        println!("    {}", dupes::describe_differences(&group.differences));
        if let Some(line) = dupes::describe_partial_fixes(&group.partial_fixes) {
            println!("    {line}");
        }
        print_previously(&group.review);
    }
}

fn print_namesakes(namesakes: &[dupes::Namesakes]) {
    println!(
        "Private functions with the same name in several files ({})",
        namesakes.len()
    );
    for namesake in namesakes {
        println!();
        println!("  {}  {}", namesake.name, namesake.review.id());
        for (version, copies) in namesake.versions.iter().enumerate() {
            // Numbered only when there's more than one, to tell them apart.
            let label = if namesake.versions.len() > 1 {
                format!("{} ", version + 1)
            } else {
                String::new()
            };
            for copy in copies {
                println!(
                    "    {label}{}:{}-{}",
                    copy.path.display(),
                    copy.lines.start(),
                    copy.lines.end()
                );
            }
        }
        println!("    {}", namesake.describe());
        if let Some(line) = dupes::describe_partial_fixes(&namesake.partial_fixes) {
            println!("    {line}");
        }
        print_previously(&namesake.review);
    }
}

fn print_layout(root: &Path) -> ExitCode {
    let groups = match layout::find(root).and_then(|mut groups| {
        layout::drop_reviewed(&mut groups, &Reviewed::load(root)?);
        Ok(groups)
    }) {
        Ok(groups) => groups,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut text = String::new();
    report::text::layout(&mut text, &groups);
    if text.is_empty() {
        println!(
            "No siblings laid out differently, of {} sibling groups found.",
            groups.len()
        );
    } else {
        print!("{text}");
    }
    ExitCode::SUCCESS
}

fn print_coupling(root: &Path) -> ExitCode {
    let found = coupling::find(root).and_then(|mut pairs| {
        coupling::drop_reviewed(&mut pairs, &Reviewed::load(root)?);
        Ok((pairs, config::hotspots(root)?.window_days))
    });
    let (pairs, days) = match found {
        Ok(found) => found,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    if pairs.is_empty() {
        println!(
            "No files in different directories changed together in {} or more commits in the last {days} days.",
            coupling::MIN_SHARED_COMMITS
        );
        return ExitCode::SUCCESS;
    }
    println!("Files apart that changed together in the last {days} days");
    println!("{}", report::text::COUPLING_KEY);
    let mut text = String::new();
    report::text::coupling(&mut text, &pairs);
    print!("{text}");
    ExitCode::SUCCESS
}

/// Why a finding reported again was reviewed before.
fn print_previously(review: &Review) {
    if let Some(line) = &review.previously {
        println!("    {line}");
    }
}

fn run_review(root: &Path, id: &str, reason: &str) -> ExitCode {
    match reviewed::review(root, id, reason) {
        Ok(done) => {
            println!("{done}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("workbench: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_init(root: &Path, with_skill: bool) -> ExitCode {
    match init::run(root, with_skill) {
        Ok(done) => {
            for line in done {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("workbench: {err}");
            ExitCode::FAILURE
        }
    }
}

fn write_report(root: &Path, out: &Path) -> ExitCode {
    match report::gather(root).and_then(|report| report::html::write(&report, out)) {
        Ok(()) => {
            println!("{}", out.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("workbench: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_report(root: &Path) -> ExitCode {
    match report::gather(root) {
        Ok(report) => {
            print!("{}", report::text::report(&report));
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("workbench: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `arg` is relative to `cwd`, but the file is shown relative to `root`.
fn print_file(root: &Path, cwd: &Path, arg: &str) -> ExitCode {
    let Some(path) = in_repo(root, cwd, arg) else {
        eprintln!("workbench: {arg} is outside the repository");
        return ExitCode::FAILURE;
    };
    let path = path.as_path();
    // Checked before the history walk so a typo fails fast.
    let spec = format!("HEAD:{}", path.display());
    if !git::git(root, &["cat-file", "-t", &spec]).is_ok_and(|t| t.trim() == "blob") {
        eprintln!("workbench: {} is not a file in HEAD", path.display());
        return ExitCode::FAILURE;
    }
    let report = match report::gather(root) {
        Ok(report) => report,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    let Some(file) = report.file(path) else {
        eprintln!(
            "workbench: {} is skipped, as workbench ignores binary, generated and hidden files",
            path.display()
        );
        return ExitCode::FAILURE;
    };
    print!("{}", report::text::file(&report, &file));
    ExitCode::SUCCESS
}

/// `name` is a built-in, as config commands spell it, or any `[[measure]]` in
/// the repo's config, so a new plugin can be tried on one file.
fn print_measure(root: &Path, cwd: &Path, name: &str, arg: &str) -> ExitCode {
    match measure_one(root, cwd, name, arg) {
        Ok(measures::Values::File(value)) => println!("{value}"),
        Ok(measures::Values::Functions(functions)) => {
            for function in functions {
                println!(
                    "{} {}-{} {}",
                    function.name.as_deref().unwrap_or("(anonymous)"),
                    function.lines.start(),
                    function.lines.end(),
                    function.value
                );
            }
        }
        Err(message) => {
            eprint!("{message}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// The error is the whole message to print.
fn measure_one(root: &Path, cwd: &Path, name: &str, arg: &str) -> Result<measures::Values, String> {
    let command = measure_command(root, name)?;
    let path = in_repo(root, cwd, arg)
        .ok_or_else(|| format!("workbench: {arg} is outside the repository\n"))?;
    let bytes = fs::read(root.join(&path)).map_err(|err| format!("workbench: {arg}: {err}\n"))?;
    let values = match command {
        config::Command::BuiltIn(built_in) => built_in::built_in(built_in, &path, &bytes),
        config::Command::Script(command) => {
            let value = plugins::Runner::new(root)
                .and_then(|runner| runner.run(name, &command, &path, &bytes))
                .map_err(|err| format!("workbench: {err}\n"))?
                .ok_or_else(|| plugins::untrusted_notice(&[(name, &command)]))?;
            Some(measures::Values::File(value))
        }
    };
    values.ok_or_else(|| {
        format!("workbench: {name} can't measure {arg}, as it's binary or has no parser\n")
    })
}

fn measure_command(root: &Path, name: &str) -> Result<config::Command, String> {
    if let Some(built_in) = config::BUILT_IN_MEASURES.iter().find(|&&b| b == name) {
        return Ok(config::Command::BuiltIn(built_in));
    }
    let measures = config::measures(root).map_err(|err| format!("workbench: {err}\n"))?;
    if let Some(measure) = measures.get(name) {
        return Ok(measure.command.clone());
    }
    let listed: Vec<&str> = measures.keys().map(String::as_str).collect();
    Err(format!(
        "workbench: there's no measure {name}. Built in: {}. In .workbench/config.toml: {}\n",
        config::BUILT_IN_MEASURES.join(", "),
        listed.join(", ")
    ))
}

/// `arg`, relative to `cwd`, as a path relative to `root`, or `None` if it's
/// outside the repo.
fn in_repo(root: &Path, cwd: &Path, arg: &str) -> Option<PathBuf> {
    // Lexical rather than canonicalize, which would fail for a path deleted
    // from the working tree but still in HEAD.
    let mut absolute = PathBuf::new();
    for part in cwd.join(arg).components() {
        match part {
            Component::ParentDir => {
                absolute.pop();
            }
            Component::CurDir => {}
            part => absolute.push(part),
        }
    }
    Some(absolute.strip_prefix(root).ok()?.to_path_buf())
}

fn find_repo_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

fn run_trust(root: &Path) -> ExitCode {
    // Shows what's trusted as it's trusted, so the user sees what they agreed to.
    let shown = config::measures(root).and_then(|measures| {
        let trusted = plugins::Trust::load()?.trust(root, &measures)?;
        if trusted.is_empty() {
            return Ok("No plugin measures needed trusting.\n".to_string());
        }
        let mut text = String::new();
        for measure in &trusted {
            text.push_str(&format!("{}: {}\n", measure.name, measure.command));
            for file in &measure.files {
                text.push_str(&format!("  covers {file}\n"));
            }
        }
        let plural = if trusted.len() == 1 { "" } else { "s" };
        text.push_str(&format!("Trusted {} measure{plural}.\n", trusted.len()));
        Ok(text)
    });
    match shown {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("workbench: {err}");
            ExitCode::FAILURE
        }
    }
}
