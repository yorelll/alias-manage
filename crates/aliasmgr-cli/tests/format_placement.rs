use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "aliasmgr-format-placement-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    ))
}

fn binary() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aliasmgr"));
    // Never let the developer's or CI's real config root leak into these tests.
    command.env_remove("ALIASMGR_CONFIG_DIR");
    command
}

fn run(config: &Path, args: &[&str]) -> Output {
    binary()
        .arg("--config-dir")
        .arg(config)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn assert_ok(output: &Output, context: &str) {
    assert!(
        output.status.success(),
        "{context} failed with {:?}: {}",
        output.status.code(),
        stderr(output)
    );
}

fn json_names(output: &Output, context: &str) -> Vec<String> {
    assert_ok(output, context);
    let value: serde_json::Value = serde_json::from_str(&stdout(output)).unwrap_or_else(|error| {
        panic!(
            "{context}: stdout must be JSON: {error}\n{}",
            stdout(output)
        )
    });
    let rows = value.as_array().unwrap_or_else(|| {
        panic!(
            "{context}: JSON output must be an array\n{}",
            stdout(output)
        )
    });
    rows.iter()
        .map(|row| {
            row.get("name")
                .and_then(|name| name.as_str())
                .unwrap_or_else(|| panic!("{context}: row lacks string `name`: {row}"))
                .to_owned()
        })
        .collect()
}

fn seed(config: &Path) {
    for (name, program, tag) in [("gs", "git", "git"), ("py", "python3", "work")] {
        let output = run(
            config,
            &[
                "add",
                name,
                "--exec",
                program,
                "--arg",
                "status",
                "--shell",
                "bash",
                "--tag",
                tag,
                "--allow-missing-loader",
                "--no-sync",
            ],
        );
        assert_ok(&output, &format!("seed add {name}"));
    }
}

#[test]
fn list_and_find_accept_format_before_and_after_the_subcommand() {
    let root = temp_root("both-positions");
    seed(&root);

    // Global placement (pre-existing contract).
    let names = json_names(
        &run(&root, &["--format", "json", "list"]),
        "global list json",
    );
    assert_eq!(names, vec!["gs", "py"]);
    let names = json_names(
        &run(&root, &["--format", "json", "find", "gs", "--fuzzy"]),
        "global find json",
    );
    assert_eq!(names, vec!["gs"]);
    let names = json_names(
        &run(&root, &["--format=json", "list"]),
        "global list --format=json",
    );
    assert_eq!(names, vec!["gs", "py"]);

    // Subcommand placement (doc/help example spelling; previously exit 2).
    let names = json_names(
        &run(&root, &["list", "--format", "json"]),
        "trailing list json",
    );
    assert_eq!(names, vec!["gs", "py"]);
    let names = json_names(
        &run(&root, &["list", "--tag", "git", "--format", "json"]),
        "list --tag --format json",
    );
    assert_eq!(names, vec!["gs"]);
    let names = json_names(
        &run(
            &root,
            &[
                "list", "--sort", "name", "--desc", "--limit", "1", "--format", "json",
            ],
        ),
        "list sort/desc/limit then --format json",
    );
    assert_eq!(names, vec!["py"]);
    let names = json_names(
        &run(&root, &["list", "--format=json", "--tag", "work"]),
        "list --format=json before --tag",
    );
    assert_eq!(names, vec!["py"]);

    let names = json_names(
        &run(&root, &["find", "gs", "--fuzzy", "--format", "json"]),
        "find --fuzzy --format json",
    );
    assert_eq!(names, vec!["gs"]);
    let names = json_names(
        &run(
            &root,
            &[
                "find", "git", "--field", "target", "--limit", "5", "--tag", "git", "--format",
                "json",
            ],
        ),
        "find with field/limit/tag then --format json",
    );
    assert_eq!(names, vec!["gs"]);
    let names = json_names(
        &run(&root, &["find", "--format", "json", "py", "--fuzzy"]),
        "find --format json before query",
    );
    assert_eq!(names, vec!["py"]);

    // Default remains table whether --format is absent or explicitly table.
    let table = run(&root, &["list"]);
    assert_ok(&table, "default table list");
    assert!(
        stdout(&table).starts_with("NAME\tTARGET\tDESCRIPTION\tTAGS\tENABLED\n"),
        "{}",
        stdout(&table)
    );
    let table = run(&root, &["list", "--format", "table"]);
    assert_ok(&table, "explicit table list");
    assert!(
        stdout(&table).starts_with("NAME\tTARGET\tDESCRIPTION\tTAGS\tENABLED\n"),
        "{}",
        stdout(&table)
    );
    let table = run(&root, &["find", "gs", "--fuzzy", "--format", "table"]);
    assert_ok(&table, "explicit table find");
    assert!(
        stdout(&table).starts_with("NAME\tTARGET\tDESCRIPTION\tTAGS\tENABLED\n"),
        "{}",
        stdout(&table)
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn subcommand_format_overrides_global_format_at_runtime() {
    let root = temp_root("precedence");
    seed(&root);

    // Global json is overridden by trailing table.
    let table = run(&root, &["--format", "json", "list", "--format", "table"]);
    assert_ok(&table, "global json + trailing table list");
    assert!(
        stdout(&table).starts_with("NAME\tTARGET\tDESCRIPTION\tTAGS\tENABLED\n"),
        "{}",
        stdout(&table)
    );
    let table = run(
        &root,
        &[
            "--format", "json", "find", "gs", "--fuzzy", "--format", "table",
        ],
    );
    assert_ok(&table, "global json + trailing table find");
    assert!(
        stdout(&table).starts_with("NAME\tTARGET\tDESCRIPTION\tTAGS\tENABLED\n"),
        "{}",
        stdout(&table)
    );

    // Global table is overridden by trailing json.
    let names = json_names(
        &run(&root, &["--format", "table", "list", "--format", "json"]),
        "global table + trailing json list",
    );
    assert_eq!(names, vec!["gs", "py"]);
    let names = json_names(
        &run(
            &root,
            &["--format", "table", "find", "gs", "--format", "json"],
        ),
        "global table + trailing json find",
    );
    assert_eq!(names, vec!["gs"]);

    // Explicit global json without a subcommand value still applies.
    let names = json_names(
        &run(&root, &["--format", "json", "list", "--tag", "work"]),
        "global json only list",
    );
    assert_eq!(names, vec!["py"]);

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn invalid_format_values_after_subcommands_exit_2() {
    for args in [
        vec!["list", "--format", "yaml"],
        vec!["find", "gs", "--format", "yaml"],
        vec!["list", "--format"],
        vec!["find", "gs", "--format"],
    ] {
        let output = run(&PathBuf::from(std::env::temp_dir()), &args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must be a clap usage error: {}",
            stderr(&output)
        );
    }

    // Other global-only options keep their pre-subcommand placement.
    for args in [
        vec!["list", "--quiet"],
        vec!["list", "--config-dir", "/tmp/other"],
        vec!["get", "gs", "--format", "json"],
    ] {
        let output = run(&PathBuf::from(std::env::temp_dir()), &args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?} must remain rejected after the subcommand: {}",
            stderr(&output)
        );
    }
}

#[test]
fn doctor_format_json_is_unchanged_by_subcommand_format_support() {
    let root = temp_root("doctor");
    std::fs::create_dir_all(&root).unwrap();

    let output = run(&root, &["doctor", "--format", "json"]);
    assert_ok(&output, "doctor --format json");
    let value: serde_json::Value =
        serde_json::from_str(&stdout(&output)).expect("doctor --format json must emit JSON");
    assert!(value.as_array().is_some(), "doctor JSON must be an array");

    // Global --format before doctor does not change doctor's own format
    // decision; doctor without its own --format keeps the text report.
    let output = run(&root, &["--format", "json", "doctor"]);
    assert_ok(&output, "global json doctor");
    assert!(
        !stdout(&output).trim_start().starts_with('['),
        "doctor without its own --format must keep the text report: {}",
        stdout(&output)
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn chinese_help_documents_subcommand_format_and_commands_still_work() {
    let root = temp_root("zh");
    seed(&root);

    let set = run(&root, &["language", "zh"]);
    assert_ok(&set, "language zh");

    let list_help = run(&root, &["list", "--help"]);
    assert_ok(&list_help, "list --help zh");
    let list_help = stdout(&list_help);
    assert!(list_help.contains("--format"), "{list_help}");
    assert!(
        list_help.contains("此命令的输出格式（覆盖全局 --format）"),
        "{list_help}"
    );
    assert!(list_help.contains("table（人类可读表格）"), "{list_help}");
    assert!(list_help.contains("json（机器可读 JSON）"), "{list_help}");

    let find_help = run(&root, &["find", "--help"]);
    assert_ok(&find_help, "find --help zh");
    let find_help = stdout(&find_help);
    assert!(find_help.contains("--format"), "{find_help}");
    assert!(
        find_help.contains("此命令的输出格式（覆盖全局 --format）"),
        "{find_help}"
    );
    for leaked in ["Possible values", "[default:"] {
        assert!(!list_help.contains(leaked), "{list_help}");
        assert!(!find_help.contains(leaked), "{find_help}");
    }

    let names = json_names(&run(&root, &["list", "--format", "json"]), "zh list json");
    assert_eq!(names, vec!["gs", "py"]);
    let names = json_names(
        &run(&root, &["find", "gs", "--fuzzy", "--format", "json"]),
        "zh find json",
    );
    assert_eq!(names, vec!["gs"]);

    let _ = std::fs::remove_dir_all(root);
}
