use std::fs;
use std::io;
use std::path::Path;

use crate::config;

const GITIGNORE: &str = "\
# Generated output. The rest of this directory, like config.toml and
# reviewed.toml, is meant to be committed.
report.html
*-files/
metrics.db
";

const SKILL: &str = include_str!("../skills/workbench/SKILL.md");

/// Sets up `.workbench/` in the repo, and optionally the agent skill. Safe to run
/// again: existing files are kept, except the skill, which workbench owns and so
/// updates to match the installed version.
pub fn run(root: &Path, with_skill: bool) -> io::Result<Vec<String>> {
    let mut done = Vec::new();

    let dir = root.join(".workbench");
    fs::create_dir_all(&dir)?;
    let gitignore = dir.join(".gitignore");
    if gitignore.exists() {
        done.push("Kept .workbench/.gitignore".to_string());
    } else {
        fs::write(&gitignore, GITIGNORE)?;
        done.push("Created .workbench/.gitignore".to_string());
    }

    let config = dir.join("config.toml");
    if config.exists() {
        done.push("Kept .workbench/config.toml".to_string());
    } else {
        fs::write(&config, config::DEFAULT_FILE)?;
        done.push("Created .workbench/config.toml".to_string());
    }

    if with_skill {
        let skill_dir = root.join(".claude").join("skills").join("workbench");
        let skill = skill_dir.join("SKILL.md");
        let verb = if skill.exists() { "Updated" } else { "Created" };
        fs::create_dir_all(&skill_dir)?;
        fs::write(&skill, SKILL)?;
        done.push(format!("{verb} .claude/skills/workbench/SKILL.md"));
    }

    Ok(done)
}
