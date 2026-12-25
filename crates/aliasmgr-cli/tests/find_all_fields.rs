use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "aliasmgr-find-all-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn run(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aliasmgr"))
        .arg("--config-dir")
        .arg(config)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn result_names(output: &Output) -> Vec<String> {
    let text = stdout(output);
    let mut lines = text.lines();
    let header = lines.next().unwrap_or_default();
    assert!(header.starts_with("NAME\tTARGET\t"), "{text}");
    lines
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').next().unwrap_or_default().to_string())
        .collect()
}

fn find(config: &Path, args: &[&str]) -> Vec<String> {
    let output = run(config, args);
    assert!(
        output.status.success(),
        "find {args:?} failed: {}",
        stderr(&output)
    );
    result_names(&output)
}

#[test]
fn find_default_all_matches_description_tags_shells_and_target_type() {
    let root = temp_root("all");
    let config = root.join("config");
    // A real executable that does not collide with the search terms below.
    let tool = if cfg!(windows) { "cmd" } else { "/bin/echo" };
    for args in [
        vec![
            "add",
            "a1",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "alpha desc",
            "--tag",
            "git",
            "--tag",
            "vcs",
            "--tag",
            "deploy",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a2",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "beta desc",
            "--tag",
            "git",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a3",
            "--exec",
            tool,
            "--shell",
            "zsh",
            "--description",
            "gamma",
            "--tag",
            "other",
            "--target-type",
            "python_script",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a4",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "pwsh target",
            "--target-type",
            "powershell_script",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a5",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "sh target",
            "--target-type",
            "shell_script",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a6",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "java target",
            "--target-type",
            "java_jar",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a7",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "cd target",
            "--target-type",
            "change_directory",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a8",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--description",
            "batch target",
            "--target-type",
            "batch",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "a9",
            "--exec",
            tool,
            "--shell",
            "powershell5",
            "--description",
            "shell five",
            "--target-type",
            "cmdlet",
            "--allow-missing-loader",
            "--no-sync",
        ],
    ] {
        let add = run(&config, &args);
        assert!(add.status.success(), "add failed: {}", stderr(&add));
    }

    // Default --field all covers description, tags, shells and target type.
    assert_eq!(find(&config, &["find", "alpha"]), vec!["a1"]);
    assert_eq!(find(&config, &["find", "git"]), vec!["a1", "a2"]);
    assert_eq!(find(&config, &["find", "vcs"]), vec!["a1"]);
    assert_eq!(find(&config, &["find", "deploy"]), vec!["a1"]);
    assert_eq!(find(&config, &["find", "zsh"]), vec!["a3"]);
    assert_eq!(find(&config, &["find", "python"]), vec!["a3"]);
    assert_eq!(find(&config, &["find", "a0"]), Vec::<String>::new());

    // Target-type and shell names match documented/CLI/serde snake_case and
    // legacy Debug spellings; substring queries keep the existing weights.
    assert_eq!(find(&config, &["find", "python_script"]), vec!["a3"]);
    assert_eq!(find(&config, &["find", "pythonscript"]), vec!["a3"]);
    assert_eq!(find(&config, &["find", "python script"]), vec!["a3"]);
    assert_eq!(
        find(&config, &["find", "native_executable"]),
        vec!["a1", "a2"]
    );
    assert_eq!(
        find(&config, &["find", "nativeexecutable"]),
        vec!["a1", "a2"]
    );
    assert_eq!(find(&config, &["find", "powershell_script"]), vec!["a4"]);
    assert_eq!(find(&config, &["find", "power_shell_script"]), vec!["a4"]);
    assert_eq!(find(&config, &["find", "powershellscript"]), vec!["a4"]);
    assert_eq!(
        find(&config, &["find", "shell_script"]),
        vec!["a5", "a4"],
        "exact shell_script outranks powershell_script substring"
    );
    assert_eq!(find(&config, &["find", "java_jar"]), vec!["a6"]);
    assert_eq!(find(&config, &["find", "change_directory"]), vec!["a7"]);
    assert_eq!(find(&config, &["find", "batch"]), vec!["a8"]);
    assert_eq!(find(&config, &["find", "cmdlet"]), vec!["a9"]);
    assert_eq!(find(&config, &["find", "powershell5"]), vec!["a9"]);
    assert_eq!(find(&config, &["find", "power_shell5"]), vec!["a9"]);
    assert_eq!(find(&config, &["find", "powershell 5"]), vec!["a9"]);

    // --fuzzy adds subsequence matching for description/tags in `all`.
    assert_eq!(find(&config, &["find", "alpa"]), Vec::<String>::new());
    assert_eq!(find(&config, &["find", "alpa", "--fuzzy"]), vec!["a1"]);
    assert_eq!(find(&config, &["find", "dply", "--fuzzy"]), vec!["a1"]);
    assert_eq!(find(&config, &["find", "otr", "--fuzzy"]), vec!["a3"]);

    // Explicit --field selectors keep their field scoping.
    assert_eq!(
        find(&config, &["find", "alpha", "--field", "description"]),
        vec!["a1"]
    );
    assert_eq!(
        find(&config, &["find", "alpha", "--field", "name"]),
        Vec::<String>::new()
    );
    assert_eq!(
        find(&config, &["find", "git", "--field", "tags"]),
        vec!["a1", "a2"]
    );
    assert_eq!(
        find(&config, &["find", "zsh", "--field", "shells"]),
        vec!["a3"]
    );
    assert_eq!(
        find(&config, &["find", "python", "--field", "target_type"]),
        vec!["a3"]
    );
    assert_eq!(
        find(
            &config,
            &["find", "python_script", "--field", "target_type"]
        ),
        vec!["a3"]
    );
    assert_eq!(
        find(
            &config,
            &["find", "native_executable", "--field", "target_type"]
        ),
        vec!["a1", "a2"]
    );
    assert_eq!(
        find(
            &config,
            &["find", "change_directory", "--field", "target_type"]
        ),
        vec!["a7"]
    );
    assert_eq!(
        find(&config, &["find", "powershell5", "--field", "shells"]),
        vec!["a9"]
    );
    assert_eq!(
        find(&config, &["find", "power_shell5", "--field", "shells"]),
        vec!["a9"]
    );
    assert_eq!(
        find(&config, &["find", "posix_sh", "--field", "shells"]),
        Vec::<String>::new()
    );
    assert_eq!(
        find(&config, &["find", "a3", "--field", "name"]),
        vec!["a3"]
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn delimiter_only_queries_do_not_match_every_enum_value() {
    let root = temp_root("delimiters");
    let config = root.join("config");
    let tool = if cfg!(windows) { "cmd" } else { "/bin/echo" };
    for args in [
        vec![
            "add",
            "b1",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--target-type",
            "batch",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "b2",
            "--exec",
            tool,
            "--shell",
            "powershell5",
            "--allow-missing-loader",
            "--no-sync",
        ],
        vec![
            "add",
            "b3",
            "--exec",
            tool,
            "--shell",
            "bash",
            "--target-type",
            "python_script",
            "--allow-missing-loader",
            "--no-sync",
        ],
    ] {
        let add = run(&config, &args);
        assert!(add.status.success(), "add failed: {}", stderr(&add));
    }

    for query in [" ", "___"] {
        for extra in [
            vec![],
            vec!["--field", "target_type"],
            vec!["--field", "shells"],
            vec!["--fuzzy"],
        ] {
            let mut args = vec!["find", query];
            args.extend(extra.iter().copied());
            assert_eq!(
                find(&config, &args),
                Vec::<String>::new(),
                "separator-only query {query:?} args={extra:?}"
            );
        }
    }

    // "_" only matches direct substrings that actually contain "_":
    // native_executable/python_script target types and the serde power_shell5.
    assert_eq!(find(&config, &["find", "_"]), vec!["b2", "b3"]);
    assert_eq!(
        find(&config, &["find", "_", "--field", "target_type"]),
        vec!["b2", "b3"]
    );
    assert_eq!(
        find(&config, &["find", "_", "--field", "shells"]),
        vec!["b2"]
    );
    // Normalized multi-word queries still match snake_case enum values.
    assert_eq!(find(&config, &["find", "python script"]), vec!["b3"]);
    assert_eq!(find(&config, &["find", "pythonscript"]), vec!["b3"]);

    let _ = std::fs::remove_dir_all(root);
}
