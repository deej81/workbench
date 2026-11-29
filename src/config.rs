// Loading `.workbench/config.toml`, and settings that will move there.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use toml::{Table, Value};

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

/// How much of their names and values private functions sharing a name must
/// have in common to be reported as copies of one function. Below it they're
/// unrelated helpers that happen to share a generic name like `decode`.
pub const NAMESAKES_ALIKE_PERCENT: usize = 50;

/// The config file `workbench init` writes, which also holds the defaults for
/// sections a repo's own file leaves out.
pub const DEFAULT_FILE: &str = include_str!("default_config.toml");

/// The measures `workbench measure` runs itself, by the name it takes.
pub const BUILT_IN_MEASURES: [&str; 3] = ["function-lines", "nesting-depth", "file-lines"];

/// The debt a reading over a measure's `warn`, and over its `fail`, adds where the
/// measure doesn't set its own.
pub const DEFAULT_WARN_COST: usize = 1;
pub const DEFAULT_FAIL_COST: usize = 3;

/// Gitignore-style patterns for the paths a command skips: those `[ignore]`
/// lists, then the `ignore` list of each of `sections`, like `tools.dupes`.
pub fn ignored(root: &Path, sections: &[&str]) -> io::Result<Vec<String>> {
    let listed = |name: &str, key: &str| -> io::Result<Vec<String>> {
        patterns(&merged(root, name)?[key], || {
            in_file(format!("[{name}] {key} must be a list of patterns"))
        })
    };
    let mut ignored = listed("ignore", "paths")?;
    for section in sections {
        ignored.extend(listed(section, "ignore")?);
    }
    Ok(ignored)
}

/// Whether `workbench check` and `workbench validate` run the tool whose
/// section is `[tools.<name>]`.
pub fn in_check(root: &Path, name: &str) -> io::Result<bool> {
    let section = format!("tools.{name}");
    merged(root, &section)?["check"]
        .as_bool()
        .ok_or_else(|| in_file(format!("[{section}] check must be true or false")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `workbench measure <name>`, which workbench runs in-process.
    BuiltIn(&'static str),
    /// Given a file's path, it prints a number.
    Script(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measure {
    pub about: String,
    pub command: Command,
    /// Gitignore-style patterns for the files it measures, empty for every file.
    pub paths: Vec<String>,
    /// Gitignore-style patterns for files it skips, even where `paths` matches.
    pub ignore: Vec<String>,
    pub warn: usize,
    pub fail: usize,
    /// The debt a reading over `warn` adds to its file.
    pub warn_cost: usize,
    /// The debt a reading over `fail` adds, in place of `warn_cost`.
    pub fail_cost: usize,
}

/// Each `[[measure]]`, by name. A repo that lists any replaces the defaults
/// whole, so a measure it leaves out is off.
pub fn measures(root: &Path) -> io::Result<BTreeMap<String, Measure>> {
    let (repo, defaults) = files(root)?;
    let not_entries = || in_file("measure must be a list of entries, like [[measure]]");
    let entries = repo
        .get("measure")
        .unwrap_or(&defaults["measure"])
        .as_array()
        .ok_or_else(not_entries)?;
    let mut measures = BTreeMap::new();
    for (i, entry) in entries.iter().enumerate() {
        let entry = entry.as_table().ok_or_else(not_entries)?;
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| in_file(format!("[[measure]] number {} must have a name", i + 1)))?;
        if measures
            .insert(name.to_string(), measure(name, entry)?)
            .is_some()
        {
            return Err(in_file(format!("[[measure]] {name} is listed twice")));
        }
    }
    Ok(measures)
}

fn measure(name: &str, entry: &Table) -> io::Result<Measure> {
    let err = |detail: String| in_file(format!("[[measure]] {name} {detail}"));
    let settings = [
        "name",
        "about",
        "command",
        "paths",
        "ignore",
        "warn",
        "fail",
        "warn_cost",
        "fail_cost",
    ];
    if let Some(key) = entry.keys().find(|key| !settings.contains(&key.as_str())) {
        return Err(err(format!("has no setting {key}")));
    }
    let get = |key: &str| {
        entry
            .get(key)
            .ok_or_else(|| err(format!("must have {key}")))
    };
    let text = |key: &str| {
        get(key)?
            .as_str()
            .ok_or_else(|| err(format!("{key} must be text")))
    };
    let level = |key: &str| {
        whole_number(get(key)?).ok_or_else(|| err(format!("{key} must be a whole number")))
    };
    let cost = |key: &str, default: usize| match entry.get(key) {
        Some(value) => {
            whole_number(value).ok_or_else(|| err(format!("{key} must be a whole number")))
        }
        None => Ok(default),
    };
    let command = text("command")?;
    let command = match command.strip_prefix("workbench measure ") {
        Some(built_in) => Command::BuiltIn(
            BUILT_IN_MEASURES
                .into_iter()
                .find(|&m| m == built_in)
                .ok_or_else(|| err(format!("command: workbench has no measure {built_in}")))?,
        ),
        None => Command::Script(command.to_string()),
    };
    let list = |key: &str| match entry.get(key) {
        Some(list) => patterns(list, || err(format!("{key} must be a list of patterns"))),
        None => Ok(Vec::new()),
    };
    let measure = Measure {
        about: text("about")?.to_string(),
        command,
        paths: list("paths")?,
        ignore: list("ignore")?,
        warn: level("warn")?,
        fail: level("fail")?,
        warn_cost: cost("warn_cost", DEFAULT_WARN_COST)?,
        fail_cost: cost("fail_cost", DEFAULT_FAIL_COST)?,
    };
    if measure.warn > measure.fail {
        return Err(err("warn must be no more than fail".to_string()));
    }
    Ok(measure)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotspots {
    pub window_days: usize,
    pub min_changes: usize,
}

pub fn hotspots(root: &Path) -> io::Result<Hotspots> {
    let section = merged(root, "hotspots")?;
    let setting = |key: &str| {
        whole_number(&section[key])
            .ok_or_else(|| in_file(format!("[hotspots] {key} must be a whole number")))
    };
    Ok(Hotspots {
        window_days: setting("window_days")?,
        min_changes: setting("min_changes")?,
    })
}

/// An error in a repo's `.workbench/config.toml`, saying where it is.
pub fn in_file(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!(".workbench/config.toml: {err}"))
}

/// The repo's config, empty if it has none, and the defaults.
fn files(root: &Path) -> io::Result<(Table, Table)> {
    let repo = fs::read_to_string(root.join(".workbench/config.toml")).unwrap_or_default();
    let repo: Table = repo.parse().map_err(in_file)?;
    // Left unread, the paths they skip would quietly start being checked.
    for (old, new) in [("metrics", "measures"), ("dupes", "tools.dupes")] {
        if repo.contains_key(old) {
            return Err(in_file(format!(
                "[{old}] is now called [{new}], so rename it"
            )));
        }
    }
    let defaults: Table = DEFAULT_FILE
        .parse()
        .expect("the default config is valid TOML");
    Ok((repo, defaults))
}

fn as_section<'a>(name: &str, value: &'a Value) -> io::Result<&'a Table> {
    value
        .as_table()
        .ok_or_else(|| in_file(format!("{name} must be a section, like [{name}]")))
}

/// A section's defaults, with each setting the repo's file has in place of its
/// default. Settings without a default are rejected, as they're likely typos.
/// `name` can be nested, like `tools.dupes`.
fn merged(root: &Path, name: &str) -> io::Result<Table> {
    let (repo, defaults) = files(root)?;
    let mut merged = name
        .split('.')
        .try_fold(&defaults, |table, part| table.get(part)?.as_table())
        .expect("the default config has the section")
        .clone();
    let mut section = Some(&repo);
    for part in name.split('.') {
        section = match section.and_then(|table| table.get(part)) {
            Some(value) => Some(as_section(name, value)?),
            None => None,
        };
    }
    let Some(section) = section else {
        return Ok(merged);
    };
    for (key, value) in section {
        if !merged.contains_key(key) {
            return Err(in_file(format!("[{name}] has no setting {key}")));
        }
        merged.insert(key.clone(), value.clone());
    }
    Ok(merged)
}

fn whole_number(value: &Value) -> Option<usize> {
    value.as_integer().and_then(|n| usize::try_from(n).ok())
}

fn patterns(list: &Value, not_patterns: impl Fn() -> io::Error) -> io::Result<Vec<String>> {
    list.as_array()
        .ok_or_else(&not_patterns)?
        .iter()
        .map(|pattern| {
            pattern
                .as_str()
                .map(str::to_string)
                .ok_or_else(&not_patterns)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str, config: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("workbench-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        if let Some(config) = config {
            fs::write(dir.join(".workbench/config.toml"), config).unwrap();
        }
        dir
    }

    #[test]
    fn sections_left_out_keep_their_defaults() {
        for config in [None, Some("[ignore]\npaths = []\n")] {
            let dir = repo("config-defaults", config);
            let measures = measures(&dir).unwrap();
            let hotspots = hotspots(&dir).unwrap();
            fs::remove_dir_all(&dir).unwrap();

            let levels: Vec<_> = measures
                .iter()
                .map(|(name, m)| (name.as_str(), &m.command, m.warn, m.fail))
                .collect();
            assert_eq!(
                levels,
                [
                    ("file_lines", &Command::BuiltIn("file-lines"), 500, 1000),
                    (
                        "function_lines",
                        &Command::BuiltIn("function-lines"),
                        40,
                        80
                    ),
                    ("nesting_depth", &Command::BuiltIn("nesting-depth"), 4, 6),
                ],
                "{config:?}"
            );
            assert!(measures.values().all(|m| m.paths.is_empty()), "{config:?}");
            assert_eq!(
                hotspots,
                Hotspots {
                    window_days: 90,
                    min_changes: 3
                },
                "{config:?}"
            );
        }
    }

    #[test]
    fn a_repo_measure_list_replaces_the_defaults() {
        let config = r#"
            [[measure]]
            name = "function_lines"
            about = "Shorter here."
            command = "workbench measure function-lines"
            warn = 30
            fail = 30

            [[measure]]
            name = "service_locator"
            about = "Hides dependencies."
            command = "scripts/count ServiceLocator"
            paths = ["*.cs"]
            warn = 0
            fail = 5
        "#;
        let dir = repo("config-measures", Some(config));
        let measures = measures(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(
            measures,
            BTreeMap::from([
                (
                    "function_lines".to_string(),
                    Measure {
                        about: "Shorter here.".to_string(),
                        command: Command::BuiltIn("function-lines"),
                        paths: Vec::new(),
                        ignore: Vec::new(),
                        warn: 30,
                        fail: 30,
                        warn_cost: 1,
                        fail_cost: 3,
                    }
                ),
                (
                    "service_locator".to_string(),
                    Measure {
                        about: "Hides dependencies.".to_string(),
                        command: Command::Script("scripts/count ServiceLocator".to_string()),
                        paths: vec!["*.cs".to_string()],
                        ignore: Vec::new(),
                        warn: 0,
                        fail: 5,
                        warn_cost: 1,
                        fail_cost: 3,
                    }
                ),
            ])
        );
    }

    #[test]
    fn settings_left_out_of_hotspots_keep_their_defaults() {
        let dir = repo("config-hotspots", Some("[hotspots]\nmin_changes = 5\n"));
        let hotspots = hotspots(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(
            hotspots,
            Hotspots {
                window_days: 90,
                min_changes: 5
            }
        );
    }

    #[test]
    fn bad_settings_are_reported() {
        let measure = |settings: &str| {
            format!("[[measure]]\nabout = \"a\"\ncommand = \"count\"\n{settings}\n")
        };
        let configs = [
            (
                measure("name = \"a\"\nwarn = 1"),
                "[[measure]] a must have fail",
            ),
            (
                measure("warn = 1\nfail = 2"),
                "[[measure]] number 1 must have a name",
            ),
            (
                measure("name = \"a\"\nwarn = -1\nfail = 2"),
                "[[measure]] a warn must be a whole number",
            ),
            (
                measure("name = \"a\"\nwarn = 1\nfail = \"2\""),
                "[[measure]] a fail must be a whole number",
            ),
            (
                measure("name = \"a\"\nwarn = 3\nfail = 2"),
                "[[measure]] a warn must be no more than fail",
            ),
            (
                measure("name = \"a\"\nwarn = 1\nfail = 2\nerror = 3"),
                "[[measure]] a has no setting error",
            ),
            (
                measure("name = \"a\"\nwarn = 1\nfail = 2\npaths = \"*.cs\""),
                "[[measure]] a paths must be a list of patterns",
            ),
            (
                measure("name = \"a\"\nwarn = 1\nfail = 2")
                    + &measure("name = \"a\"\nwarn = 1\nfail = 2"),
                "[[measure]] a is listed twice",
            ),
            (
                "[[measure]]\nname = \"a\"\nabout = \"a\"\ncommand = \"workbench measure lines\"\nwarn = 1\nfail = 2\n".to_string(),
                "[[measure]] a command: workbench has no measure lines",
            ),
            (
                "measure = 1\n".to_string(),
                "measure must be a list of entries, like [[measure]]",
            ),
            (
                "[measure]\nname = \"a\"\n".to_string(),
                "measure must be a list of entries, like [[measure]]",
            ),
        ];
        for (config, detail) in configs {
            let dir = repo("config-bad-measures", Some(&config));
            let err = measures(&dir).unwrap_err();
            fs::remove_dir_all(&dir).unwrap();
            assert_eq!(
                err.to_string(),
                format!(".workbench/config.toml: {detail}"),
                "{config}"
            );
        }

        let configs = [
            (
                "[hotspots]\nwindow_days = 1.5\n",
                "[hotspots] window_days must be a whole number",
            ),
            (
                "[hotspots]\nmin_changes = -3\n",
                "[hotspots] min_changes must be a whole number",
            ),
            (
                "[hotspots]\nwindow = 30\n",
                "[hotspots] has no setting window",
            ),
        ];
        for (config, detail) in configs {
            let dir = repo("config-bad-hotspots", Some(config));
            let err = hotspots(&dir).unwrap_err();
            fs::remove_dir_all(&dir).unwrap();
            assert_eq!(
                err.to_string(),
                format!(".workbench/config.toml: {detail}"),
                "{config}"
            );
        }
    }

    #[test]
    fn old_section_names_are_errors() {
        for (old, new) in [("metrics", "measures"), ("dupes", "tools.dupes")] {
            let config = format!("[{old}]\nignore = [\"gen/**\"]\n");
            let dir = repo("config-old-names", Some(&config));
            let err = ignored(&dir, &[new]).unwrap_err();
            fs::remove_dir_all(&dir).unwrap();
            assert_eq!(
                err.to_string(),
                format!(".workbench/config.toml: [{old}] is now called [{new}], so rename it")
            );
        }
    }

    #[test]
    fn tool_settings_left_out_keep_their_defaults() {
        let dir = repo(
            "config-tools",
            Some("[tools]\nignore = [\"gen/**\"]\n[tools.layout]\ncheck = true\n"),
        );
        let dupes = ignored(&dir, &["tools", "tools.dupes"]).unwrap();
        let checked = (
            in_check(&dir, "dupes").unwrap(),
            in_check(&dir, "layout").unwrap(),
        );
        let typo = fs::write(dir.join(".workbench/config.toml"), "[tools.dupez]\n")
            .map(|()| ignored(&dir, &["tools", "tools.dupes"]));
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(dupes.first().map(String::as_str), Some("gen/**"));
        assert!(dupes.contains(&"**/tests/**".to_string()), "{dupes:?}");
        assert_eq!(checked, (true, true));
        assert_eq!(
            typo.unwrap().unwrap_err().to_string(),
            ".workbench/config.toml: [tools] has no setting dupez"
        );
    }
}
