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
    let measure =
        |settings: &str| format!("[[measure]]\nabout = \"a\"\ncommand = \"count\"\n{settings}\n");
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
