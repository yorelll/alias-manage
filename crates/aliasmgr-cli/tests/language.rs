use aliasmgr_core::config::{AppConfig, AppPaths};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "aliasmgr-language-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    ))
}

fn binary() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aliasmgr"));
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
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_string()
}

fn assert_ok(output: Output, expected_stdout: &str) {
    assert!(
        output.status.success(),
        "command failed: {}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), expected_stdout);
}

fn write_config(root: &Path, language: Option<&str>) {
    std::fs::create_dir_all(root).unwrap();
    let paths = AppPaths {
        root: root.to_path_buf(),
    };
    let mut config = AppConfig::default();
    if let Some(language) = language {
        config.runtime.language = language.to_owned();
    }
    config.save(&paths).unwrap();
    if language.is_none() {
        let serialized = std::fs::read_to_string(paths.config_file()).unwrap();
        let legacy = serialized
            .lines()
            .filter(|line| !line.trim_start().starts_with("language ="))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(paths.config_file(), legacy).unwrap();
    }
}

fn write_zh_with_profiles(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    let paths = AppPaths {
        root: root.to_path_buf(),
    };
    let mut config = AppConfig::default();
    config.runtime.language = "zh".into();
    config.shells.bash_rc_path = Some(root.join("bashrc"));
    config.shells.zsh_rc_path = Some(root.join("zshrc"));
    config.shells.powershell5_profile_path = Some(root.join("ps5-profile.ps1"));
    config.shells.powershell7_profile_path = Some(root.join("ps7-profile.ps1"));
    config.save(&paths).unwrap();
}

#[test]
fn language_command_defaults_to_english_and_switches_pack() {
    let root = temp_root("default-switch");
    let _ = std::fs::remove_dir_all(&root);

    assert_ok(run(&root, &["language"]), "Current language: en (English)");
    assert!(
        !root.join("config.toml").exists(),
        "reading the default language must not create config.toml"
    );

    let set_zh = run(&root, &["language", "zh"]);
    assert!(set_zh.status.success(), "{}", stderr(&set_zh));
    // The confirmation for a switch follows the newly selected language.
    assert_eq!(stdout(&set_zh), "语言已设置为 zh（中文）。");
    let saved = std::fs::read_to_string(root.join("config.toml")).unwrap();
    assert!(saved.contains("language = \"zh\""), "{saved}");

    assert_ok(run(&root, &["language"]), "当前语言: zh（中文）");

    let set_en = run(&root, &["language", "en"]);
    assert!(set_en.status.success(), "{}", stderr(&set_en));
    assert_eq!(stdout(&set_en), "Language set to en (English).");
    let saved = std::fs::read_to_string(root.join("config.toml")).unwrap();
    assert!(saved.contains("language = \"en\""), "{saved}");
    assert_ok(run(&root, &["language"]), "Current language: en (English)");

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn language_set_preserves_other_fields_unknown_keys_and_writes_atomically() {
    let root = temp_root("preserve");
    std::fs::create_dir_all(&root).unwrap();
    let paths = AppPaths { root: root.clone() };
    let mut config = AppConfig::default();
    config.backups.rc_keep = 7;
    config.backups.generated_keep = 8;
    config.backups.db_keep = 9;
    config.logs.keep_files = 4;
    config.runtime.default_shell = Some("zsh".into());
    config.runtime.allow_relative_paths = true;
    config.runtime.auto_sync = false;
    config.shells.enabled = vec!["bash".into()];
    config.shells.bash_rc_path = Some(root.join("custom-bashrc"));
    config.save(&paths).unwrap();
    let saved = std::fs::read_to_string(paths.config_file()).unwrap();
    std::fs::write(
        paths.config_file(),
        format!("custom_key = \"keep-me\"\n{saved}"),
    )
    .unwrap();

    let output = run(&root, &["language", "zh"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "语言已设置为 zh（中文）。");

    let loaded = paths.load_config().unwrap();
    assert_eq!(loaded.runtime.language, "zh");
    assert_eq!(loaded.backups.rc_keep, 7);
    assert_eq!(loaded.backups.generated_keep, 8);
    assert_eq!(loaded.backups.db_keep, 9);
    assert_eq!(loaded.logs.keep_files, 4);
    assert_eq!(loaded.runtime.default_shell.as_deref(), Some("zsh"));
    assert!(loaded.runtime.allow_relative_paths);
    assert!(!loaded.runtime.auto_sync);
    assert_eq!(loaded.shells.enabled, vec!["bash".to_string()]);
    assert_eq!(loaded.shells.bash_rc_path, Some(root.join("custom-bashrc")));
    assert_eq!(
        loaded
            .extra
            .get("custom_key")
            .and_then(|value| value.as_str()),
        Some("keep-me")
    );

    // Atomic replacement leaves no sibling temporary files behind.
    let leftovers = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("config.toml") && name != "config.toml")
        .collect::<Vec<_>>();
    assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn invalid_language_is_a_usage_error_and_leaves_config_unchanged() {
    let root = temp_root("invalid-value");
    write_config(&root, Some("zh"));
    let before = std::fs::read_to_string(root.join("config.toml")).unwrap();

    for value in ["fr", "EN", "english", ""] {
        let output = run(&root, &["language", value]);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{value}: {}",
            stderr(&output)
        );
        assert_eq!(
            std::fs::read_to_string(root.join("config.toml")).unwrap(),
            before,
            "invalid value {value} must not write config.toml"
        );
    }

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn old_and_invalid_persisted_language_values_read_as_english() {
    let legacy = temp_root("legacy");
    write_config(&legacy, None);
    assert_ok(
        run(&legacy, &["language"]),
        "Current language: en (English)",
    );

    let invalid = temp_root("invalid-persisted");
    write_config(&invalid, Some("fr"));
    assert_ok(
        run(&invalid, &["language"]),
        "Current language: en (English)",
    );
    // Setting a valid value repairs the persisted configuration.
    let output = run(&invalid, &["language", "zh"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let saved = std::fs::read_to_string(invalid.join("config.toml")).unwrap();
    assert!(saved.contains("language = \"zh\""), "{saved}");

    let _ = std::fs::remove_dir_all(legacy);
    let _ = std::fs::remove_dir_all(invalid);
}

#[test]
fn broken_config_reports_config_error_and_save_failures_keep_existing_mapping() {
    let malformed = temp_root("malformed");
    std::fs::create_dir_all(&malformed).unwrap();
    std::fs::write(malformed.join("config.toml"), "not = [valid").unwrap();
    let output = run(&malformed, &["language"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("configuration error"),
        "{}",
        stderr(&output)
    );

    // A config root that is a file cannot be created: the existing I/O mapping
    // (exit 13) is preserved for save failures.
    let not_a_directory = temp_root("root-is-file");
    std::fs::write(&not_a_directory, "file").unwrap();
    let output = run(&not_a_directory, &["language", "zh"]);
    assert_eq!(
        output.status.code(),
        Some(13),
        "stderr: {}",
        stderr(&output)
    );
    assert!(stderr(&output).contains("I/O error"), "{}", stderr(&output));

    let _ = std::fs::remove_file(&not_a_directory);
    let _ = std::fs::remove_dir_all(malformed);
}

#[test]
fn config_dir_flag_and_environment_select_the_help_language_before_parsing() {
    let zh = temp_root("help-zh");
    let en = temp_root("help-en");
    write_config(&zh, Some("zh"));
    write_config(&en, Some("en"));

    // Explicit `--config-dir <PATH>`.
    let zh_help = run(&zh, &["--help"]);
    assert!(zh_help.status.success());
    assert!(stdout(&zh_help).contains("用法:"), "{}", stdout(&zh_help));
    // Explicit `--config-dir=<PATH>`.
    let zh_eq = binary()
        .arg(format!("--config-dir={}", zh.display()))
        .arg("--help")
        .output()
        .unwrap();
    assert!(zh_eq.status.success());
    assert!(stdout(&zh_eq).contains("用法:"), "{}", stdout(&zh_eq));

    // ALIASMGR_CONFIG_DIR is used when the flag is absent.
    let env_zh = binary()
        .env("ALIASMGR_CONFIG_DIR", &zh)
        .arg("--help")
        .output()
        .unwrap();
    assert!(env_zh.status.success());
    assert!(stdout(&env_zh).contains("用法:"), "{}", stdout(&env_zh));
    let env_zh_get = binary()
        .env("ALIASMGR_CONFIG_DIR", &zh)
        .arg("language")
        .output()
        .unwrap();
    assert!(env_zh_get.status.success());
    assert_eq!(stdout(&env_zh_get), "当前语言: zh（中文）");

    // The explicit flag wins over the environment. Duplicate flags remain a
    // clap usage error (the pre-parse scanner takes the last one, covered by
    // the library unit tests; parsing behavior is unchanged).
    let explicit_en = binary()
        .env("ALIASMGR_CONFIG_DIR", &zh)
        .arg("--config-dir")
        .arg(&en)
        .arg("--help")
        .output()
        .unwrap();
    assert!(explicit_en.status.success());
    assert!(
        stdout(&explicit_en).contains("Usage:"),
        "{}",
        stdout(&explicit_en)
    );
    let duplicate = binary()
        .env("ALIASMGR_CONFIG_DIR", &zh)
        .arg("--config-dir")
        .arg(&zh)
        .arg("--config-dir")
        .arg(&en)
        .arg("--help")
        .output()
        .unwrap();
    assert_eq!(duplicate.status.code(), Some(2));
    assert!(stderr(&duplicate).contains("cannot be used multiple times"));

    // Empty environment value falls through to the English default.
    let missing = temp_root("help-missing");
    let empty_env = binary()
        .env("ALIASMGR_CONFIG_DIR", OsStr::new(""))
        .arg("--config-dir")
        .arg(&missing)
        .arg("--help")
        .output()
        .unwrap();
    assert!(empty_env.status.success());
    assert!(
        stdout(&empty_env).contains("Usage:"),
        "{}",
        stdout(&empty_env)
    );

    let _ = std::fs::remove_dir_all(zh);
    let _ = std::fs::remove_dir_all(en);
}

#[test]
fn help_commands_are_localized_and_keep_exit_codes() {
    let zh = temp_root("help-commands-zh");
    let en = temp_root("help-commands-en");
    write_config(&zh, Some("zh"));
    write_config(&en, Some("en"));
    let broken = temp_root("help-broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("config.toml"), "not = [valid").unwrap();
    let invalid = temp_root("help-invalid");
    write_config(&invalid, Some("fr"));

    // English default and explicit English config.
    for root in [&en, &broken, &invalid] {
        let long = run(root, &["--help"]);
        assert_eq!(long.status.code(), Some(0));
        let text = stdout(&long);
        for expected in ["Usage:", "Commands:", "Show or set the shared UI language"] {
            assert!(text.contains(expected), "missing {expected} in:\n{text}");
        }
        for argv in [
            vec!["add", "--help"],
            vec!["help", "language"],
            vec!["language", "-h"],
            vec!["language", "--help"],
        ] {
            let output = run(root, &argv);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{argv:?}: {}",
                stderr(&output)
            );
            let text = stdout(&output);
            assert!(
                text.contains("Usage:") && text.contains("EXAMPLES"),
                "{argv:?}:\n{text}"
            );
        }
        let language_help = run(root, &["language", "--help"]);
        assert!(
            stdout(&language_help).contains("set and atomically save"),
            "{}",
            stdout(&language_help)
        );
    }

    // Chinese config localizes root help, every key command help and the
    // auto-generated `help` subcommand itself.
    let zh_root = run(&zh, &["--help"]);
    assert_eq!(zh_root.status.code(), Some(0));
    let text = stdout(&zh_root);
    for expected in [
        "Alias Manager 将命令别名保存在",
        "用法:",
        "命令:",
        "选项:",
        "<命令>",
        "显示或设置共享的界面语言",
    ] {
        assert!(text.contains(expected), "missing {expected} in:\n{text}");
    }
    for leaked in ["Usage:", "Commands:", "Options:", "EXAMPLES"] {
        assert!(
            !text.contains(leaked),
            "English leaked {leaked} in:\n{text}"
        );
    }
    let short = run(&zh, &["-h"]);
    assert_eq!(short.status.code(), Some(0));
    assert!(
        stdout(&short).contains("跨平台命令别名管理器"),
        "{}",
        stdout(&short)
    );

    for argv in [
        vec!["add", "-h"],
        vec!["add", "--help"],
        vec!["help", "language"],
        vec!["language", "-h"],
        vec!["language", "--help"],
        vec!["shell", "install", "--help"],
    ] {
        let output = run(&zh, &argv);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{argv:?}: {}",
            stderr(&output)
        );
        let text = stdout(&output);
        assert!(
            text.contains("用法:") && text.contains("示例"),
            "{argv:?}:\n{text}"
        );
        assert!(!text.contains("Usage:"), "{argv:?}:\n{text}");
    }
    assert!(stdout(&run(&zh, &["add", "--help"])).contains("创建新的别名记录"));
    assert!(stdout(&run(&zh, &["help", "language"])).contains("不带参数时打印"));
    assert!(stdout(&run(&zh, &["language", "-h"])).contains("显示或设置共享的界面语言"));

    // Possible values, per-value descriptions, defaults and usage placeholders
    // are localized in rendered help, not merely present in a lookup table.
    let add_help = stdout(&run(&zh, &["add", "--help"]));
    for expected in [
        "whitelist（仅允许在列出的目录内执行）",
        "blacklist（拒绝在列出的目录内执行）",
        "native_executable（直接运行可执行文件，默认）",
        "python_script（分类为 Python；仍直接运行可执行文件）",
        "batch（运行 .bat/.cmd 目标，并增加元字符检查）",
        "change_directory（切换调用目录而不是运行工具）",
        "absolute（将可执行文件视为绝对路径或 PATH 查找，默认）",
        "relative_to_working_directory（相对于工作目录解释可执行文件）",
        "默认: bash",
        "<名称>",
    ] {
        assert!(
            add_help.contains(expected),
            "missing {expected} in:\n{add_help}"
        );
    }
    assert!(!add_help.contains("Possible values"), "{add_help}");
    assert!(!add_help.contains("[default:"), "{add_help}");

    let update_help = stdout(&run(&zh, &["update", "--help"]));
    for expected in [
        "whitelist（仅允许在列出的目录内执行）",
        "blacklist（拒绝在列出的目录内执行）",
        "python_script（分类为 Python；仍直接运行可执行文件）",
        "change_directory（切换调用目录而不是运行工具）",
        "relative_to_working_directory（相对于工作目录解释可执行文件）",
    ] {
        assert!(
            update_help.contains(expected),
            "missing {expected} in:\n{update_help}"
        );
    }
    assert!(!update_help.contains("Possible values"), "{update_help}");

    let doctor_help = stdout(&run(&zh, &["doctor", "--help"]));
    for expected in ["table（文本报告）", "json（机器可读 JSON）"] {
        assert!(
            doctor_help.contains(expected),
            "missing {expected} in:\n{doctor_help}"
        );
    }
    let language_help_zh = stdout(&run(&zh, &["language", "--help"]));
    for expected in ["en（English）", "zh（中文）", "[语言]"] {
        assert!(
            language_help_zh.contains(expected),
            "missing {expected} in:\n{language_help_zh}"
        );
    }

    // Auto-generated help topics and usage placeholders are localized too.
    let help_help = run(&zh, &["help", "help"]);
    assert_eq!(help_help.status.code(), Some(0), "{}", stderr(&help_help));
    let help_help_text = stdout(&help_help);
    assert!(
        help_help_text.contains("用法:") && help_help_text.contains("help [命令]"),
        "help help usage was not localized:\n{help_help_text}"
    );
    let nested_help = run(&zh, &["help", "shell", "help"]);
    assert_eq!(
        nested_help.status.code(),
        Some(0),
        "{}",
        stderr(&nested_help)
    );
    assert!(
        stdout(&nested_help).contains("shell help [命令]"),
        "{}",
        stdout(&nested_help)
    );
    let shell_help = run(&zh, &["shell", "--help"]);
    assert_eq!(shell_help.status.code(), Some(0), "{}", stderr(&shell_help));
    assert!(
        stdout(&shell_help).contains("<命令>"),
        "{}",
        stdout(&shell_help)
    );
    // English keeps its original auto-generated placeholders.
    let english_help_help = run(&en, &["help", "help"]);
    assert!(
        stdout(&english_help_help).contains("help [COMMAND]"),
        "{}",
        stdout(&english_help_help)
    );

    // Usage errors remain exit 2 in both modes.
    for root in [&zh, &en] {
        let unknown = run(root, &["definitely-not-a-command"]);
        assert_eq!(unknown.status.code(), Some(2));
        let invalid_language = run(root, &["language", "fr"]);
        assert_eq!(invalid_language.status.code(), Some(2));
    }
    let version = run(&zh, &["--version"]);
    assert_eq!(version.status.code(), Some(0));

    let _ = std::fs::remove_dir_all(zh);
    let _ = std::fs::remove_dir_all(en);
    let _ = std::fs::remove_dir_all(broken);
    let _ = std::fs::remove_dir_all(invalid);
}

#[test]
fn chinese_lifecycle_messages_errors_and_preflight_follow_the_mode() {
    let root = temp_root("zh-lifecycle");
    write_zh_with_profiles(&root);

    // Preflight failure is localized and keeps exit 12.
    let refused = run(&root, &["add", "gs", "--exec", "git", "--shell", "bash"]);
    assert_eq!(
        refused.status.code(),
        Some(12),
        "stderr: {}",
        stderr(&refused)
    );
    assert!(
        stderr(&refused).contains("Shell 集成未就绪")
            && stderr(&refused).contains("运行 `aliasmgr doctor`"),
        "{}",
        stderr(&refused)
    );

    // --allow-missing-loader warns in Chinese and succeeds.
    let added = run(
        &root,
        &[
            "add",
            "gs",
            "--exec",
            "git",
            "--shell",
            "bash",
            "--allow-missing-loader",
        ],
    );
    assert!(added.status.success(), "{}", stderr(&added));
    assert_eq!(stdout(&added), "别名已添加。");
    assert!(stderr(&added).contains("警告："), "{}", stderr(&added));

    assert_ok(run(&root, &["enable", "gs"]), "别名已启用。");
    assert_ok(run(&root, &["disable", "gs"]), "别名已禁用。");
    let updated = run(
        &root,
        &[
            "update",
            "gs",
            "--description",
            "changed",
            "--allow-missing-loader",
        ],
    );
    assert!(updated.status.success(), "{}", stderr(&updated));
    assert_eq!(stdout(&updated), "别名已更新。");
    assert_ok(run(&root, &["rename", "gs", "gs2"]), "别名已改名。");

    // Non-interactive confirmation failure keeps exit 14 and is localized.
    let confirm = run(&root, &["remove", "gs2"]);
    assert_eq!(
        confirm.status.code(),
        Some(14),
        "stderr: {}",
        stderr(&confirm)
    );
    assert_eq!(
        stderr(&confirm),
        "当前操作需要交互确认；非交互环境请使用 --yes。"
    );

    let sync = run(&root, &["sync"]);
    assert!(sync.status.success(), "{}", stderr(&sync));
    assert_eq!(stdout(&sync), "已同步 1 个 Shell 结果");

    let reload = run(&root, &["reload"]);
    assert!(reload.status.success());
    assert_eq!(
        stdout(&reload),
        "当前已打开的 Shell 不会自动更新，请执行 reload 命令。"
    );

    let export_path = root.join("aliases.json");
    let export_arg = export_path.to_str().unwrap();
    assert_ok(
        run(&root, &["export", export_arg]),
        &format!("已导出到 {export_arg}"),
    );
    let import = run(&root, &["import", export_arg]);
    assert!(import.status.success(), "{}", stderr(&import));
    let summary = stdout(&import);
    assert!(
        summary.starts_with("已导入=") && summary.contains("已跳过="),
        "{summary}"
    );

    // Shell enable/disable and install/uninstall messages, including the
    // idempotent forms.
    assert_ok(run(&root, &["shell", "enable", "bash"]), "已启用 bash 集成");
    assert_ok(run(&root, &["shell", "enable", "bash"]), "bash 集成已启用");
    assert_ok(
        run(&root, &["shell", "disable", "bash"]),
        "已禁用 bash 集成",
    );
    assert_ok(run(&root, &["shell", "disable", "bash"]), "bash 集成已禁用");
    assert_ok(
        run(&root, &["shell", "install", "bash"]),
        "已安装 bash loader",
    );
    assert_ok(
        run(&root, &["shell", "install", "bash"]),
        "bash loader 已存在",
    );
    assert_ok(
        run(&root, &["shell", "uninstall", "bash"]),
        "已移除 bash loader",
    );
    assert_ok(
        run(&root, &["shell", "uninstall", "bash"]),
        "bash loader 不存在",
    );

    // With the loader installed, a normal add passes preflight.
    assert_ok(
        run(&root, &["shell", "install", "bash"]),
        "已安装 bash loader",
    );
    let added = run(&root, &["add", "tool", "--exec", "tool", "--shell", "bash"]);
    assert!(added.status.success(), "{}", stderr(&added));
    assert_eq!(stdout(&added), "别名已添加。");
    assert_ok(run(&root, &["remove", "tool", "--yes"]), "别名已删除。");

    // CLI-generated errors are localized; exit codes are unchanged.
    let missing = run(&root, &["get", "nope"]);
    assert_eq!(missing.status.code(), Some(4));
    assert_eq!(stderr(&missing), "别名不存在: nope");
    let bad_shell = run(
        &root,
        &[
            "add",
            "bad",
            "--exec",
            "tool",
            "--shell",
            "fish",
            "--no-sync",
        ],
    );
    assert_eq!(
        bad_shell.status.code(),
        Some(1),
        "stderr: {}",
        stderr(&bad_shell)
    );
    assert!(
        stderr(&bad_shell).contains("不支持的 Shell: fish"),
        "{}",
        stderr(&bad_shell)
    );
    let bad_env = run(
        &root,
        &[
            "add",
            "bad",
            "--exec",
            "tool",
            "--env",
            "NO_EQUALS",
            "--no-sync",
        ],
    );
    assert_eq!(
        bad_env.status.code(),
        Some(1),
        "stderr: {}",
        stderr(&bad_env)
    );
    assert!(
        stderr(&bad_env).contains("无效的环境变量项（应为 KEY=VALUE）"),
        "{}",
        stderr(&bad_env)
    );

    // Uninstall message is localized; all profile paths are inside the temp root.
    assert_ok(run(&root, &["uninstall"]), "卸载完成。");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn doctor_json_follows_the_configured_language() {
    let zh_root = temp_root("zh-doctor-json");
    write_config(&zh_root, Some("zh"));
    let zh_output = run(&zh_root, &["doctor", "--format", "json"]);
    assert!(
        zh_output.status.success(),
        "doctor failed: {}",
        stderr(&zh_output)
    );
    let zh_value: serde_json::Value = serde_json::from_slice(&zh_output.stdout).unwrap();
    let zh_missing = zh_value
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["code"] == "database_missing")
        .unwrap();
    assert_eq!(zh_missing["message"], "数据库文件缺失");

    let en_root = temp_root("en-doctor-json");
    write_config(&en_root, Some("en"));
    let en_output = run(&en_root, &["doctor", "--format", "json"]);
    assert!(
        en_output.status.success(),
        "doctor failed: {}",
        stderr(&en_output)
    );
    let en_value: serde_json::Value = serde_json::from_slice(&en_output.stdout).unwrap();
    let en_missing = en_value
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["code"] == "database_missing")
        .unwrap();
    assert_eq!(en_missing["message"], "Database file is missing");
    assert_eq!(en_missing["action"], "Create or choose a config directory");
    assert_eq!(en_missing["code"], "database_missing");
    let en_text = serde_json::to_string(&en_value).unwrap();
    assert!(
        !en_text
            .chars()
            .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
        "English configuration must not leak Chinese core text: {en_text}"
    );
    let _ = std::fs::remove_dir_all(zh_root);
    let _ = std::fs::remove_dir_all(en_root);
}

#[test]
fn doctor_command_keeps_behavior_in_chinese_mode() {
    let root = temp_root("zh-doctor");
    write_config(&root, Some("zh"));
    let output = run(&root, &["doctor", "--format", "table"]);
    assert!(
        output.status.success(),
        "doctor failed: {}",
        stderr(&output)
    );
    // Doctor output keeps the non-interactive text contract; core finding
    // wording is documented as an English boundary in docs/user-guide.md.
    assert!(!stdout(&output).is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(not(feature = "tui"))]
#[test]
fn no_default_build_reports_localized_tui_unavailable() {
    let zh = temp_root("no-default-tui-zh");
    write_config(&zh, Some("zh"));
    let output = run(&zh, &["tui"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("未编译 TUI 支持"),
        "Chinese TUI rejection was not localized: {}",
        stderr(&output)
    );
    assert!(stderr(&output).contains("配置错误:"), "{}", stderr(&output));

    let en = temp_root("no-default-tui-en");
    let output = run(&en, &["tui"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("TUI support is not compiled in"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("configuration error:"),
        "{}",
        stderr(&output)
    );

    let _ = std::fs::remove_dir_all(zh);
    let _ = std::fs::remove_dir_all(en);
}

#[cfg(feature = "tui")]
#[test]
fn tui_non_tty_error_is_localized_from_shared_config() {
    let zh = temp_root("tui-nontty-zh");
    write_config(&zh, Some("zh"));
    let output = run(&zh, &["tui"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let stderr_text = stderr(&output);
    assert!(
        stderr_text.contains("TUI 需要交互式终端"),
        "Chinese non-TTY error was not localized: {stderr_text}"
    );
    assert!(
        stderr_text.contains("配置错误:"),
        "Chinese error prefix missing: {stderr_text}"
    );
    assert!(
        !stderr_text.contains("the TUI requires an interactive terminal"),
        "English message leaked in zh mode: {stderr_text}"
    );

    let en = temp_root("tui-nontty-en");
    write_config(&en, Some("en"));
    let output = run(&en, &["tui"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let stderr_text = stderr(&output);
    assert!(
        stderr_text.contains("the TUI requires an interactive terminal"),
        "{stderr_text}"
    );
    assert!(
        stderr_text.contains("configuration error:"),
        "{stderr_text}"
    );

    let _ = std::fs::remove_dir_all(zh);
    let _ = std::fs::remove_dir_all(en);
}
