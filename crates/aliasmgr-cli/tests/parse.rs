use aliasmgr_cli::cli::{Cli, Command, OutputFormat, RestrictionModeArg, ShellCommand};
use clap::Parser;

#[test]
fn parses_add_with_structured_arguments() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "add",
        "cm",
        "--exec",
        "python3",
        "--arg",
        "copymv.py",
        "--shell",
        "bash",
    ])
    .unwrap();
    match cli.command {
        Command::Add(args) => {
            assert_eq!(args.name, "cm");
            assert_eq!(args.args, vec!["copymv.py"]);
            assert_eq!(args.shell, vec!["bash"]);
        }
        _ => panic!("expected add"),
    }
}

#[test]
fn parses_leading_hyphen_arguments_as_values_for_add_and_update() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "add",
        "gl",
        "--exec",
        "git",
        "--arg",
        "status",
        "--arg",
        "--oneline",
    ])
    .unwrap();
    match cli.command {
        Command::Add(args) => assert_eq!(args.args, vec!["status", "--oneline"]),
        _ => panic!("expected add"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "update", "gl", "--arg", "--oneline"]).unwrap();
    match cli.command {
        Command::Update(args) => assert_eq!(args.args, Some(vec!["--oneline".to_string()])),
        _ => panic!("expected update"),
    }
}

#[test]
fn parses_update_optional_fields_and_conflicting_pass_args() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "update",
        "gs",
        "--exec",
        "git",
        "--shell",
        "bash",
        "--cwd",
        "/tmp",
        "--env",
        "A=1",
        "--tag",
        "git",
        "--no-pass-args",
    ])
    .unwrap();
    match cli.command {
        Command::Update(args) => {
            assert_eq!(args.name, "gs");
            assert_eq!(args.exec.as_deref(), Some("git"));
            assert_eq!(args.args, None);
            assert_eq!(args.shell, Some(vec!["bash".to_string()]));
            assert_eq!(args.cwd.as_deref(), Some("/tmp"));
            assert_eq!(args.environment, Some(vec!["A=1".to_string()]));
            assert_eq!(args.tags, Some(vec!["git".to_string()]));
            assert!(args.no_pass_args);
            assert!(!args.pass_args);
        }
        _ => panic!("expected update"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "update", "gs", "--pass-args"]).unwrap();
    match cli.command {
        Command::Update(args) => {
            assert!(args.pass_args);
            assert!(!args.no_pass_args);
        }
        _ => panic!("expected update"),
    }
    assert!(
        Cli::try_parse_from(["aliasmgr", "update", "gs", "--pass-args", "--no-pass-args"]).is_err()
    );
}

#[test]
fn parses_reload_shell_and_import_confirmation() {
    let cli = Cli::try_parse_from(["aliasmgr", "reload", "--print", "--shell", "zsh"]).unwrap();
    match cli.command {
        Command::Reload { print, shell } => {
            assert!(print);
            assert_eq!(shell.as_deref(), Some("zsh"));
        }
        _ => panic!("expected reload"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "reload", "--print"]).unwrap();
    match cli.command {
        Command::Reload { print, shell } => {
            assert!(print);
            assert_eq!(shell, None);
        }
        _ => panic!("expected reload"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "import", "file.json", "--yes"]).unwrap();
    match cli.command {
        Command::Import { file, yes, .. } => {
            assert_eq!(file, "file.json");
            assert!(yes);
        }
        _ => panic!("expected import"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "reload", "--print", "--shell", "ZSH"]).unwrap();
    match cli.command {
        Command::Reload { shell, .. } => assert_eq!(shell.as_deref(), Some("ZSH")),
        _ => panic!("expected reload"),
    }

    let cli = Cli::try_parse_from(["aliasmgr", "uninstall", "--purge-aliases", "--yes"]).unwrap();
    match cli.command {
        Command::Uninstall {
            retain,
            purge_aliases,
            yes,
        } => {
            assert!(!retain);
            assert!(purge_aliases);
            assert!(yes);
        }
        _ => panic!("expected uninstall"),
    }
    let cli = Cli::try_parse_from(["aliasmgr", "uninstall", "--purge-aliases"]).unwrap();
    match cli.command {
        Command::Uninstall { yes, .. } => assert!(!yes),
        _ => panic!("expected uninstall"),
    }
    let cli = Cli::try_parse_from(["aliasmgr", "uninstall", "--retain", "--yes"]).unwrap();
    match cli.command {
        Command::Uninstall {
            retain,
            purge_aliases,
            yes,
        } => {
            assert!(retain);
            assert!(!purge_aliases);
            assert!(yes);
        }
        _ => panic!("expected uninstall"),
    }
    let default = Cli::try_parse_from(["aliasmgr", "uninstall"]).unwrap();
    match default.command {
        Command::Uninstall {
            retain,
            purge_aliases,
            yes,
        } => {
            assert!(!retain);
            assert!(!purge_aliases);
            assert!(!yes);
        }
        _ => panic!("expected uninstall"),
    }
    assert!(Cli::try_parse_from(["aliasmgr", "uninstall", "--retain", "--purge-aliases"]).is_err());
}

#[test]
fn parses_description_and_restriction_flags() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "add",
        "rma",
        "--exec",
        "rm",
        "--description",
        "Remove build output",
        "--restrict",
        "whitelist",
        "--restrict-path",
        "/srv/project",
        "--restrict-path",
        "/srv/shared",
    ])
    .unwrap();
    match cli.command {
        Command::Add(args) => {
            assert_eq!(args.description.as_deref(), Some("Remove build output"));
            assert!(matches!(args.restrict, Some(RestrictionModeArg::Whitelist)));
            assert_eq!(args.restrict_paths, vec!["/srv/project", "/srv/shared"]);
        }
        _ => panic!("expected add"),
    }

    assert!(
        Cli::try_parse_from([
            "aliasmgr",
            "add",
            "rma",
            "--exec",
            "rm",
            "--clear-restriction"
        ])
        .is_err(),
        "add must not accept --clear-restriction"
    );

    let cli = Cli::try_parse_from([
        "aliasmgr",
        "update",
        "rma",
        "--restrict",
        "blacklist",
        "--clear-restriction",
    ]);
    assert!(
        cli.is_err(),
        "--clear-restriction must conflict with --restrict"
    );
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "update",
        "rma",
        "--restrict-path",
        "/srv",
        "--clear-restriction",
    ]);
    assert!(
        cli.is_err(),
        "--clear-restriction must conflict with --restrict-path"
    );

    let cli = Cli::try_parse_from(["aliasmgr", "update", "rma", "--clear-restriction"]).unwrap();
    match cli.command {
        Command::Update(args) => {
            assert!(args.clear_restriction);
            assert!(args.restrict.is_none());
            assert!(args.restrict_paths.is_empty());
        }
        _ => panic!("expected update"),
    }
}

#[test]
fn parses_lifecycle_and_diagnostic_commands() {
    for argv in [
        vec!["aliasmgr", "remove", "cm", "--yes"],
        vec!["aliasmgr", "find", "query", "--fuzzy", "--limit", "10"],
        vec!["aliasmgr", "list", "--sort", "updated_at", "--desc"],
        vec!["aliasmgr", "sync", "--dry-run"],
        vec!["aliasmgr", "reload", "--print"],
        vec!["aliasmgr", "doctor"],
        vec!["aliasmgr", "shell", "enable", "bash"],
        vec!["aliasmgr", "shell", "disable", "zsh"],
        vec!["aliasmgr", "import", "file.json"],
        vec!["aliasmgr", "export", "file.json"],
        vec!["aliasmgr", "uninstall", "--purge-aliases"],
        vec!["aliasmgr", "uninstall", "--retain", "--yes"],
    ] {
        Cli::try_parse_from(argv).unwrap();
    }
    let cli = Cli::try_parse_from(["aliasmgr", "shell", "detect"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::Shell {
            command: ShellCommand::Detect
        }
    ));
}

#[test]
fn global_options_parse() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "--config-dir",
        "/tmp/test",
        "--format",
        "json",
        "--quiet",
        "list",
    ])
    .unwrap();
    assert_eq!(cli.config_dir.as_deref(), Some("/tmp/test"));
    assert!(cli.quiet);
}

#[test]
fn parses_complete_search_and_list_query_options() {
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "find",
        "build",
        "--fuzzy",
        "--field",
        "description",
        "--tag",
        "work",
        "--tag",
        "python",
        "--limit",
        "7",
    ])
    .unwrap();
    match cli.command {
        Command::Find {
            query,
            fuzzy,
            field,
            limit,
            tags,
            format,
        } => {
            assert_eq!(query, "build");
            assert!(fuzzy);
            assert_eq!(field.as_deref(), Some("description"));
            assert_eq!(limit, Some(7));
            assert_eq!(tags, vec!["work", "python"]);
            assert!(format.is_none());
        }
        _ => panic!("expected find"),
    }

    let cli = Cli::try_parse_from([
        "aliasmgr",
        "--format",
        "json",
        "list",
        "--sort",
        "updated_at",
        "--desc",
        "--tag",
        "work",
        "--tag",
        "python",
        "--limit",
        "0",
    ])
    .unwrap();
    match cli.command {
        Command::List {
            sort,
            desc,
            limit,
            tags,
            format,
        } => {
            assert_eq!(sort.as_deref(), Some("updated_at"));
            assert!(desc);
            assert_eq!(limit, Some(0));
            assert_eq!(tags, vec!["work", "python"]);
            assert!(format.is_none());
            assert!(matches!(cli.format, OutputFormat::Json));
        }
        _ => panic!("expected list"),
    }
}

#[test]
fn format_is_accepted_before_and_after_list_and_find() {
    // Legacy global placement still parses.
    let cli = Cli::try_parse_from(["aliasmgr", "--format", "json", "list"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Json));
    assert!(matches!(cli.command, Command::List { format: None, .. }));

    let cli =
        Cli::try_parse_from(["aliasmgr", "--format", "json", "find", "gs", "--fuzzy"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Json));
    assert!(matches!(cli.command, Command::Find { format: None, .. }));

    // Subcommand placement used by the built-in help examples now parses.
    let cli = Cli::try_parse_from(["aliasmgr", "list", "--format", "json"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Table));
    assert!(matches!(
        cli.command,
        Command::List {
            format: Some(OutputFormat::Json),
            ..
        }
    ));

    let cli =
        Cli::try_parse_from(["aliasmgr", "find", "gs", "--fuzzy", "--format", "json"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Table));
    assert!(matches!(
        cli.command,
        Command::Find {
            format: Some(OutputFormat::Json),
            ..
        }
    ));

    // Trailing --format combines with every other list/find option.
    let cli = Cli::try_parse_from([
        "aliasmgr",
        "list",
        "--sort",
        "updated_at",
        "--desc",
        "--limit",
        "20",
        "--tag",
        "git",
        "--format",
        "json",
    ])
    .unwrap();
    match cli.command {
        Command::List {
            sort,
            desc,
            limit,
            tags,
            format,
        } => {
            assert_eq!(sort.as_deref(), Some("updated_at"));
            assert!(desc);
            assert_eq!(limit, Some(20));
            assert_eq!(tags, vec!["git"]);
            assert!(matches!(format, Some(OutputFormat::Json)));
        }
        _ => panic!("expected list"),
    }

    let cli = Cli::try_parse_from([
        "aliasmgr",
        "find",
        "build",
        "--fuzzy",
        "--field",
        "description",
        "--limit",
        "10",
        "--tag",
        "work",
        "--tag",
        "python",
        "--format",
        "json",
    ])
    .unwrap();
    match cli.command {
        Command::Find {
            query,
            fuzzy,
            field,
            limit,
            tags,
            format,
        } => {
            assert_eq!(query, "build");
            assert!(fuzzy);
            assert_eq!(field.as_deref(), Some("description"));
            assert_eq!(limit, Some(10));
            assert_eq!(tags, vec!["work", "python"]);
            assert!(matches!(format, Some(OutputFormat::Json)));
        }
        _ => panic!("expected find"),
    }

    // --format also works before other subcommand options.
    let cli =
        Cli::try_parse_from(["aliasmgr", "list", "--format", "json", "--tag", "git"]).unwrap();
    match cli.command {
        Command::List { tags, format, .. } => {
            assert_eq!(tags, vec!["git"]);
            assert!(matches!(format, Some(OutputFormat::Json)));
        }
        _ => panic!("expected list"),
    }
}

#[test]
fn subcommand_format_overrides_global_format() {
    let cli =
        Cli::try_parse_from(["aliasmgr", "--format", "json", "list", "--format", "table"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Json));
    assert!(matches!(
        cli.command,
        Command::List {
            format: Some(OutputFormat::Table),
            ..
        }
    ));

    let cli = Cli::try_parse_from([
        "aliasmgr", "--format", "table", "find", "gs", "--format", "json",
    ])
    .unwrap();
    assert!(matches!(cli.format, OutputFormat::Table));
    assert!(matches!(
        cli.command,
        Command::Find {
            format: Some(OutputFormat::Json),
            ..
        }
    ));

    // Repeating --format on the same subcommand remains a usage error.
    assert!(
        Cli::try_parse_from(["aliasmgr", "list", "--format", "json", "--format", "table"]).is_err()
    );
    assert!(Cli::try_parse_from([
        "aliasmgr", "find", "gs", "--format", "json", "--format", "json"
    ])
    .is_err());
}

#[test]
fn invalid_subcommand_format_values_are_rejected() {
    assert!(Cli::try_parse_from(["aliasmgr", "list", "--format", "yaml"]).is_err());
    assert!(Cli::try_parse_from(["aliasmgr", "find", "gs", "--format", "yaml"]).is_err());
    assert!(Cli::try_parse_from(["aliasmgr", "list", "--format"]).is_err());
    assert!(Cli::try_parse_from(["aliasmgr", "find", "gs", "--format"]).is_err());
    // --format= value spelling works in the trailing position.
    let cli = Cli::try_parse_from(["aliasmgr", "list", "--format=json"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::List {
            format: Some(OutputFormat::Json),
            ..
        }
    ));
}

#[test]
fn doctor_format_and_other_global_option_placement_are_unchanged() {
    let cli = Cli::try_parse_from(["aliasmgr", "doctor", "--format", "json"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Table));
    assert!(matches!(
        cli.command,
        Command::Doctor {
            format: Some(OutputFormat::Json)
        }
    ));

    let cli = Cli::try_parse_from(["aliasmgr", "doctor"]).unwrap();
    assert!(matches!(cli.command, Command::Doctor { format: None }));

    // Global --format still parses for doctor; doctor's own option decides.
    let cli = Cli::try_parse_from(["aliasmgr", "--format", "json", "doctor"]).unwrap();
    assert!(matches!(cli.format, OutputFormat::Json));
    assert!(matches!(cli.command, Command::Doctor { format: None }));

    // Other global options keep their before-subcommand placement only.
    let cli =
        Cli::try_parse_from(["aliasmgr", "--quiet", "--config-dir", "/tmp/cfg", "list"]).unwrap();
    assert!(cli.quiet);
    assert_eq!(cli.config_dir.as_deref(), Some("/tmp/cfg"));
    assert!(Cli::try_parse_from(["aliasmgr", "list", "--quiet"]).is_err());
    assert!(Cli::try_parse_from(["aliasmgr", "list", "--config-dir", "/tmp/cfg"]).is_err());

    // get still has no format option; global --format parses and is ignored.
    let cli = Cli::try_parse_from(["aliasmgr", "--format", "json", "get", "gs"]).unwrap();
    assert!(matches!(cli.command, Command::Get { .. }));
    assert!(Cli::try_parse_from(["aliasmgr", "get", "gs", "--format", "json"]).is_err());
}
