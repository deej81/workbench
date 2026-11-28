use std::io;
use std::path::{Path, PathBuf};

use ignore::overrides::{Override, OverrideBuilder};
use ignore::WalkBuilder;

use crate::config;

// Files nobody writes by hand. They're often huge and drown out the code people do write.
// Directory patterns use `/**` because history matching checks each file path on its own.
const IGNORED: &[&str] = &[
    // Lockfiles
    "*.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    // Vendored and minified code
    "**/vendor/**",
    "*.min.js",
    "*.min.css",
    "*.map",
    // Data and design assets
    "*.csv",
    "*.svg",
];

/// The measures, and each tool, which can skip paths of their own.
#[derive(Clone, Copy)]
pub enum Check {
    Measures,
    Dupes,
    Layout,
    Coupling,
}

impl Check {
    /// The config sections whose `ignore` lists it skips, besides `[ignore]`.
    fn sections(self) -> &'static [&'static str] {
        match self {
            Check::Measures => &["measures"],
            Check::Dupes => &["tools", "tools.dupes"],
            Check::Layout => &["tools", "tools.layout"],
            Check::Coupling => &["tools", "tools.coupling"],
        }
    }
}

pub fn ignored(root: &Path, check: Check) -> io::Result<Override> {
    let mut overrides = OverrideBuilder::new(root);
    // The repo's own lists, in `.workbench/config.toml` rather than a `.ignore`
    // file, which would hide them from ripgrep too.
    for pattern in IGNORED {
        overrides
            .add(&format!("!{pattern}"))
            .expect("built-in patterns are valid globs");
    }
    for pattern in config::ignored(root, check.sections())? {
        overrides.add(&format!("!{pattern}")).map_err(|err| {
            // The error would show the `!` added above, which isn't in the file.
            let reason = match err {
                ignore::Error::Glob { err, .. } => err,
                err => err.to_string(),
            };
            config::in_file(format!("invalid pattern {pattern:?}: {reason}"))
        })?;
    }
    overrides.build().map_err(config::in_file)
}

/// Paths, relative to `root`, of the working tree files worth analysing.
pub fn walk(root: &Path, check: Check) -> io::Result<impl Iterator<Item = PathBuf> + '_> {
    Ok(WalkBuilder::new(root)
        .overrides(ignored(root, check)?)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(move |entry| Some(entry.path().strip_prefix(root).ok()?.to_path_buf())))
}

#[cfg(test)]
mod tests;
