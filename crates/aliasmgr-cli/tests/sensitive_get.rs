use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "aliasmgr-sensitive-get-{label}-{}-{}",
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

const MARKER: &str = "SENSITIVE_MARKER_X05_GET";

const SENSITIVE_KEYS: [&str; 10] = [
    "PASSWORD",
    "password",
    "db_secret",
    "TOKEN",
    "access_token",
    "SECRET",
    "API_KEY",
    "my_api_key",
    "APIKEY",
    "XAPIKEYFILE",
];

#[test]
fn get_masks_sensitive_environment_values_and_keeps_non_sensitive_ones() {
    let root = temp_root("get");
    let config = root.join("config");
    let mut args: Vec<String> = vec![
        "add",
        "x05",
        "--exec",
        "cmd",
        "--shell",
        "bash",
        "--allow-missing-loader",
        "--no-sync",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    for key in SENSITIVE_KEYS {
        args.push("--env".into());
        args.push(format!("{key}={MARKER}"));
    }
    for value in [
        "FOO=bar",
        "EMPTY_SECRET=",
        "PATH_LIKE=C:/work",
        "TOKENIZER_NAME=not-a-secret?",
    ] {
        args.push("--env".into());
        args.push(value.into());
    }
    // `TOKENIZER_NAME` still contains TOKEN (the documented substring rule), so
    // it must be masked too; it is kept here to pin that boundary explicitly.
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let add = run(&config, &args);
    assert!(add.status.success(), "add failed: {}", stderr(&add));

    let get = run(&config, &["get", "x05"]);
    assert!(get.status.success(), "get failed: {}", stderr(&get));
    let output = stdout(&get);
    let errors = stderr(&get);

    assert!(
        !output.contains(MARKER),
        "get leaked a sensitive value: {output}"
    );
    assert!(!errors.contains(MARKER), "get stderr leaked: {errors}");
    assert!(output.contains("name: \"x05\""), "{output}");
    assert!(output.contains("executable: \"cmd\""), "{output}");
    for key in SENSITIVE_KEYS {
        assert!(
            output.contains(&format!("\"{key}\": \"***\"")),
            "missing mask for {key}: {output}"
        );
    }
    assert!(
        output.contains("\"TOKENIZER_NAME\": \"***\""),
        "substring rule must mask TOKENIZER_NAME: {output}"
    );
    assert!(
        output.contains("\"EMPTY_SECRET\": \"***\""),
        "empty sensitive values are masked too: {output}"
    );
    assert!(output.contains("\"FOO\": \"bar\""), "{output}");
    assert!(output.contains("\"PATH_LIKE\": \"C:/work\""), "{output}");
    // The debug representation is still the historical shape.
    assert!(output.starts_with("AliasRecord {"), "{output}");

    // The stored record keeps the real value; only display output is masked,
    // so exports/other commands keep their established behavior.
    let export = run(
        &config,
        &["export", root.join("out.json").to_str().unwrap()],
    );
    assert!(
        export.status.success(),
        "export failed: {}",
        stderr(&export)
    );
    let exported = std::fs::read_to_string(root.join("out.json")).unwrap();
    assert!(!exported.contains(MARKER), "{exported}");
    assert!(exported.contains("\"FOO\": \"bar\""), "{exported}");

    let list = run(&config, &["list"]);
    assert!(list.status.success(), "list failed: {}", stderr(&list));
    assert!(!stdout(&list).contains(MARKER), "{}", stdout(&list));

    // JSON list/find rows use the same display mask as `get` and export.
    for args in [
        vec!["list", "--format", "json"],
        vec!["find", "x05", "--format", "json"],
    ] {
        let output = run(&config, &args);
        assert!(
            output.status.success(),
            "{args:?} failed: {}",
            stderr(&output)
        );
        let text = stdout(&output);
        assert!(!text.contains(MARKER), "{args:?} leaked: {text}");
        assert!(!stderr(&output).contains(MARKER), "{args:?} stderr leaked");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let row = &value.as_array().unwrap()[0];
        let environment = row["environment"].as_object().unwrap();
        for key in SENSITIVE_KEYS {
            assert_eq!(
                environment.get(key).and_then(|v| v.as_str()),
                Some("***"),
                "{args:?} must mask {key}: {environment:?}"
            );
        }
        assert_eq!(
            environment.get("TOKENIZER_NAME").and_then(|v| v.as_str()),
            Some("***"),
            "{args:?} substring key: {environment:?}"
        );
        assert_eq!(
            environment.get("EMPTY_SECRET").and_then(|v| v.as_str()),
            Some("***"),
            "{args:?} empty sensitive key: {environment:?}"
        );
        assert_eq!(
            environment.get("FOO").and_then(|v| v.as_str()),
            Some("bar"),
            "{args:?} non-sensitive value: {environment:?}"
        );
        assert_eq!(
            environment.get("PATH_LIKE").and_then(|v| v.as_str()),
            Some("C:/work"),
            "{args:?} non-sensitive value: {environment:?}"
        );
        assert_eq!(row["name"].as_str(), Some("x05"), "{args:?}");
    }

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn get_masks_only_sensitive_keys_when_no_secret_is_present() {
    let root = temp_root("plain");
    let config = root.join("config");
    let add = run(
        &config,
        &[
            "add",
            "plain",
            "--exec",
            "cmd",
            "--shell",
            "bash",
            "--allow-missing-loader",
            "--no-sync",
            "--env",
            "FOO=bar",
            "--env",
            "PAGER=less",
        ],
    );
    assert!(add.status.success(), "add failed: {}", stderr(&add));

    let get = run(&config, &["get", "plain"]);
    assert!(get.status.success(), "get failed: {}", stderr(&get));
    let output = stdout(&get);
    assert!(output.contains("\"FOO\": \"bar\""), "{output}");
    assert!(output.contains("\"PAGER\": \"less\""), "{output}");
    assert!(!output.contains("***"), "{output}");

    let _ = std::fs::remove_dir_all(root);
}
