use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn a_bad_config_is_reported_rather_than_crashing() {
    let configs = [
        ("toml", "[dupes\n", "line 1"),
        (
            "glob",
            "[ignore]\npaths = [\"src/{a\"]\n",
            "invalid pattern \"src/{a\": unclosed alternate group",
        ),
        (
            "not-a-list",
            "[ignore]\npaths = \"src/**\"\n",
            "[ignore] paths must be a list of patterns",
        ),
        (
            "not-a-string",
            "[ignore]\npaths = [1]\n",
            "[ignore] paths must be a list of patterns",
        ),
        (
            "not-a-section",
            "ignore = [\"src/**\"]\n",
            "ignore must be a section, like [ignore]",
        ),
    ];
    for (name, config, detail) in configs {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bad-config-{name}"));
        let _ = fs::remove_dir_all(&dir);
        // workbench only looks for a .git directory to find the repo root.
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".workbench")).unwrap();
        fs::write(dir.join(".workbench/config.toml"), config).unwrap();

        for args in [&[][..], &["dupes"]] {
            let output = Command::new(env!("CARGO_BIN_EXE_workbench"))
                .args(args)
                .current_dir(&dir)
                .output()
                .expect("failed to run workbench");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{name} {args:?}: {stderr}");
            assert!(
                stderr.starts_with("workbench: .workbench/config.toml: ")
                    && stderr.contains(detail),
                "{name} {args:?}: {stderr}"
            );
        }
    }
}
