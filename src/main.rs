use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use stats::Summary;

mod dupes;
mod files;
mod history;
mod language;
mod report;
mod stats;

const TOP_N: usize = 10;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cwd = env::current_dir().expect("current directory is not accessible");
    let Some(root) = find_repo_root(&cwd) else {
        eprintln!("workbench: not inside a git repository");
        return ExitCode::FAILURE;
    };

    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => print_summary(&root),
        ["report"] => write_report(&root, &root.join(".workbench").join("report.html")),
        ["report", "--out", out] => write_report(&root, Path::new(out)),
        ["dupes"] => print_dupes(&root),
        _ => {
            eprintln!("usage: workbench [report [--out <path>] | dupes]");
            ExitCode::FAILURE
        }
    }
}

fn print_summary(root: &Path) -> ExitCode {
    let mut files = files::file_lengths(root);
    files::sort_longest_first(&mut files);
    let Some(summary) = Summary::new(files.iter().map(|(_, len)| *len).collect()) else {
        println!("No files found.");
        return ExitCode::SUCCESS;
    };

    println!("File length ({} files)", summary.files);
    println!("  median  {}", summary.median);
    println!("  mean    {:.1}", summary.mean);
    println!("  max     {}", summary.max);
    println!();
    println!("Longest files");
    for (path, len) in files.iter().take(TOP_N) {
        println!("  {:>6}  {}", len, path.display());
    }

    print_by_language(&files);

    ExitCode::SUCCESS
}

fn print_by_language(files: &[(PathBuf, usize)]) {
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
            summary.median,
            summary.mean,
            summary.max
        );
    }
}

fn print_dupes(root: &Path) -> ExitCode {
    let groups = dupes::find(root);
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
    for group in groups.iter().take(TOP_N) {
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
    }

    ExitCode::SUCCESS
}

fn write_report(root: &Path, out: &Path) -> ExitCode {
    match report::write(root, out) {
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

fn find_repo_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}
