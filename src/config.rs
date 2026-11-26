// Settings that will move to `.workbench/config.toml`, which so far only lists
// paths to skip.

use std::fs;
use std::io;
use std::path::Path;

use toml::Table;

/// When literal values make up at least this percentage of a block of code's
/// text, duplicate detection compares the values too instead of ignoring them.
/// Data like a table of struct entries is mostly values, and entries that only
/// share their shape aren't copies of each other. Code is usually well under
/// this, and 100 turns it off.
pub const DUPES_LITERAL_PERCENT: usize = 50;

/// A copy is reported only when at least this percentage of its tokens could
/// drift apart from the other copies. Signatures and types the compiler checks,
/// values-only bodies and calls passing parameters straight through can't.
/// Forwarding impls and trait impls that only declare things fall well under
/// this, and copied logic well over it. 0 turns it off.
pub const DUPES_DRIFT_PERCENT: usize = 55;

/// The config file `workbench init` writes, which also holds the defaults for
/// sections a repo's own file leaves out.
pub const DEFAULT_FILE: &str = include_str!("default_config.toml");

/// Gitignore-style patterns for the paths a check skips: those every check
/// skips, then those listed in its own `section`.
pub fn ignored(root: &Path, section: &str) -> io::Result<Vec<String>> {
    let repo = fs::read_to_string(root.join(".workbench/config.toml")).unwrap_or_default();
    let repo: Table = repo.parse().map_err(in_file)?;
    let defaults: Table = DEFAULT_FILE
        .parse()
        .expect("the default config is valid TOML");
    let patterns = |name: &str, key: &str| -> io::Result<Vec<String>> {
        let Some(section) = repo.get(name).or_else(|| defaults.get(name)) else {
            return Ok(Vec::new());
        };
        let section = section
            .as_table()
            .ok_or_else(|| in_file(format!("{name} must be a section, like [{name}]")))?;
        let Some(list) = section.get(key) else {
            return Ok(Vec::new());
        };
        let not_patterns = || in_file(format!("[{name}] {key} must be a list of patterns"));
        list.as_array()
            .ok_or_else(not_patterns)?
            .iter()
            .map(|pattern| {
                pattern
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(not_patterns)
            })
            .collect()
    };
    Ok([patterns("ignore", "paths")?, patterns(section, "ignore")?].concat())
}

/// An error in a repo's `.workbench/config.toml`, saying where it is.
pub fn in_file(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!(".workbench/config.toml: {err}"))
}
