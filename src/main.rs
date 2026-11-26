use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ignore::overrides::OverrideBuilder;
use ignore::WalkBuilder;

mod language;

const TOP_N: usize = 10;

// Lockfiles are generated and often huge, so they drown out the code people write.
const IGNORED: &[&str] = &["*.lock", "package-lock.json", "pnpm-lock.yaml"];

fn main() -> ExitCode {
    let cwd = env::current_dir().expect("current directory is not accessible");
    let Some(root) = find_repo_root(&cwd) else {
        eprintln!("workbench: not inside a git repository");
        return ExitCode::FAILURE;
    };

    let mut files = file_lengths(&root);
    if files.is_empty() {
        println!("No files found.");
        return ExitCode::SUCCESS;
    }

    // Ties are broken by path because walk order varies between filesystems.
    files.sort_by(|(a_path, a_len), (b_path, b_len)| b_len.cmp(a_len).then(a_path.cmp(b_path)));
    let lengths: Vec<usize> = files.iter().map(|(_, len)| *len).collect();

    println!("File length ({} files)", files.len());
    println!("  median  {}", median(&lengths));
    println!("  mean    {:.1}", mean(&lengths));
    println!("  max     {}", lengths[0]);
    println!();
    println!("Longest files");
    for (path, len) in files.iter().take(TOP_N) {
        println!("  {:>6}  {}", len, path.display());
    }

    print_by_language(&files);

    ExitCode::SUCCESS
}

/// Expects `files` sorted by length, longest first.
fn print_by_language(files: &[(PathBuf, usize)]) {
    let mut printed_header = false;
    for lang in language::ALL {
        let lengths: Vec<usize> = files
            .iter()
            .filter(|(path, _)| language::for_path(path).is_some_and(|l| l.name() == lang.name()))
            .map(|(_, len)| *len)
            .collect();
        if lengths.is_empty() {
            continue;
        }
        if !printed_header {
            println!();
            println!("By language          files  median     mean    max");
            printed_header = true;
        }
        println!(
            "  {:<18}{:>5}{:>8}{:>9.1}{:>7}",
            lang.name(),
            lengths.len(),
            median(&lengths),
            mean(&lengths),
            lengths[0]
        );
    }
}

fn find_repo_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

fn file_lengths(root: &Path) -> Vec<(PathBuf, usize)> {
    let mut overrides = OverrideBuilder::new(root);
    for pattern in IGNORED {
        overrides
            .add(&format!("!{pattern}"))
            .expect("ignore patterns are valid globs");
    }
    let overrides = overrides.build().expect("ignore patterns are valid globs");

    WalkBuilder::new(root)
        .overrides(overrides)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|entry| {
            let bytes = fs::read(entry.path()).ok()?;
            // Binary files have no meaningful line count and would skew the stats.
            if bytes.contains(&0) {
                return None;
            }
            let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
            let unterminated_last_line = bytes.last().is_some_and(|&b| b != b'\n');
            let lines = newlines + usize::from(unterminated_last_line);
            let path = entry.path().strip_prefix(root).ok()?.to_path_buf();
            Some((path, lines))
        })
        .collect()
}

/// Expects `sorted` in descending order.
fn median(sorted: &[usize]) -> f64 {
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) as f64 / 2.0
    } else {
        sorted[mid] as f64
    }
}

fn mean(values: &[usize]) -> f64 {
    values.iter().sum::<usize>() as f64 / values.len() as f64
}
