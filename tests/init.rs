use std::fs;
use std::path::Path;
use std::process::Command;

fn workbench(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("failed to run workbench");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("output is not UTF-8")
}

#[test]
fn init_sets_up_the_repo_and_is_safe_to_rerun() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("init");
    let _ = fs::remove_dir_all(&dir);
    // workbench only looks for a .git directory to find the repo root.
    fs::create_dir_all(dir.join(".git")).unwrap();

    assert_eq!(
        workbench(&dir, &["init"]),
        "Created .workbench/.gitignore\nCreated .workbench/config.toml\n"
    );
    let config = fs::read_to_string(dir.join(".workbench/config.toml")).unwrap();
    assert!(config.contains("[tools.dupes]"));
    assert!(!dir.join(".claude").exists());

    fs::write(dir.join(".workbench/.gitignore"), "custom\n").unwrap();
    fs::write(dir.join(".workbench/config.toml"), "# custom\n").unwrap();
    assert_eq!(
        workbench(&dir, &["init", "--skill"]),
        "Kept .workbench/.gitignore\nKept .workbench/config.toml\nCreated .claude/skills/workbench/SKILL.md\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join(".workbench/.gitignore")).unwrap(),
        "custom\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join(".workbench/config.toml")).unwrap(),
        "# custom\n"
    );

    assert_eq!(
        workbench(&dir, &["init", "--skill"]),
        "Kept .workbench/.gitignore\nKept .workbench/config.toml\nUpdated .claude/skills/workbench/SKILL.md\n"
    );
    let skill = fs::read_to_string(dir.join(".claude/skills/workbench/SKILL.md")).unwrap();
    assert!(skill.starts_with("---\nname: workbench\n"));
}
