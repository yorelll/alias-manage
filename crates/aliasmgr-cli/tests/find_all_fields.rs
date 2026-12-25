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
        find(&config, &["find", "a3", "--field", "name"]),
        vec!["a3"]
    );

    let _ = std::fs::remove_dir_all(root);
}
