use std::env;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use stats::Summary;

mod check;
mod config;
mod dupes;
// Nothing generates embeddings yet.
#[allow(dead_code)]
mod embeddings;
mod files;
mod health;
mod history;
mod init;
mod language;
mod layout;
// Nothing runs plugin measures yet, only trusts them.
#[allow(dead_code)]
mod plugins;
mod report;
mod stats;

const LONGEST_FILES: usize = 5;

const PRIMER: &str = "\
workbench: code quality metrics and refactoring insights for this repo

  workbench init [--skill]       set up .workbench/, and optionally the agent skill
  workbench check [--base REV]   list problems your uncommitted changes introduced
  workbench dupes                list duplicated code
  workbench layout               list features laid out unlike their siblings
  workbench report [--out PATH]  write an HTML report of metrics over git history
  workbench report --text        print the report as compact text, for agents
  workbench file PATH            print what workbench knows about one file
  workbench trust                trust this repo's plugin measures to run, once reviewed
  workbench version              print the version and commit it was built from
";

fn help(command: &str) -> Option<&'static str> {
    Some(match command {
        "init" => {
            "\
workbench init [--skill]: set up .workbench/, and optionally the agent skill

  --skill  also install the Claude Code skill
"
        }
        "check" => {
            "\
workbench check [--base REV]: list problems your uncommitted changes introduced

  --base REV  compare with REV instead of HEAD, e.g. main to check a whole branch
"
        }
        "dupes" => "workbench dupes: list duplicated code\n",
        "layout" => "workbench layout: list features laid out unlike their siblings\n",
        "report" => {
            "\
workbench report [--out PATH | --text]: write an HTML report of metrics over git history

  --out PATH  write it to PATH instead of .workbench/report.html
  --text      print the report as compact text, for agents
"
        }
        "file" => "workbench file PATH: print what workbench knows about one file\n",
        "trust" => {
            "\
workbench trust: trust this repo's plugin measures to run, once reviewed

Plugin measures run commands from .workbench/config.toml, so they're skipped
until trusted. Changing a command, a file it names or anything in
.workbench/measures/ needs trusting again.
"
        }
        "version" => "workbench version: print the version and commit it was built from\n",
        _ => return None,
    })
}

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
    match args.as_slice() {
        [] => print_summary(&root),
        ["help" | "--help" | "-h"] => {
            print!("{PRIMER}");
            ExitCode::SUCCESS
        }
        [command, "--help" | "-h"] if help(command).is_some() => {
            print!("{}", help(command).unwrap_or_default());
            ExitCode::SUCCESS
        }
        ["init"] => run_init(&root, false),
        ["init", "--skill"] => run_init(&root, true),
        ["report"] => write_report(&root, &root.join(".workbench").join("report.html")),
        ["report", "--out", out] => write_report(&root, Path::new(out)),
        ["report", "--text"] => print_report(&root),
        ["file", path] => print_file(&root, &cwd, path),
        ["dupes"] => print_dupes(&root),
        ["layout"] => print_layout(&root),
        ["trust"] => run_trust(&root),
        ["check"] => print_check(&root, "HEAD"),
        ["check", "--base", base] => print_check(&root, base),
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
    let mut files = match files::file_measures(root) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    files::sort_longest_first(&mut files);
    let measures: Vec<files::Measures> = files.iter().map(|(_, measures)| *measures).collect();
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

fn print_by_language(files: &[(PathBuf, files::Measures)]) {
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
    let groups = match dupes::find(root) {
        Ok(groups) => groups,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::FAILURE;
        }
    };
    if groups.is_empty() {
        println!("No duplicated code found.");
        return ExitCode::SUCCESS;
    }

    let total: usize = groups.iter().map(dupes::Group::duplicated_lines).sum();
    println!(
        "Duplicated code ({} groups, {} duplicated lines)",
        groups.len(),
        total
    );
    for group in &groups {
        println!();
        println!(
            "  {} duplicated lines ({} lines × {} copies)",
            group.duplicated_lines(),
            group.lines(),
            group.copies.len()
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
    }

    ExitCode::SUCCESS
}

fn print_layout(root: &Path) -> ExitCode {
    let groups = match layout::find(root) {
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

fn print_check(root: &Path, base: &str) -> ExitCode {
    let dupes = match check::introduced_dupes(root, base) {
        Ok(dupes) => dupes,
        Err(err) => {
            eprintln!("workbench: {err}");
            return ExitCode::from(2);
        }
    };
    if dupes.is_empty() {
        println!("No problems introduced since {base}.");
        return ExitCode::SUCCESS;
    }

    let plural = if dupes.len() == 1 { "" } else { "s" };
    println!("{} problem{plural} introduced since {base}", dupes.len());
    for dupe in &dupes {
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

    ExitCode::FAILURE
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
    let Ok(path) = absolute.strip_prefix(root) else {
        eprintln!("workbench: {arg} is outside the repository");
        return ExitCode::FAILURE;
    };
    // Checked before the history walk so a typo fails fast.
    let spec = format!("HEAD:{}", path.display());
    if !history::git(root, &["cat-file", "-t", &spec]).is_ok_and(|t| t.trim() == "blob") {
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
