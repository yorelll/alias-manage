mod cli;
mod cli_i18n;
mod commands;
mod exit_code;
mod messages;
mod output;

use clap::FromArgMatches;
use std::ffi::OsString;

fn parse_cli() -> cli::Cli {
    let args: Vec<OsString> = std::env::args_os().collect();
    // Scheme B: choose the language pack before clap parses so `--help`,
    // `-h`, and `help <COMMAND>` are localized too. A bad or missing config
    // falls back to English and never changes parsing or exit codes.
    let language = cli_i18n::detect_language_from_args(&args);
    cli_i18n::set_current_language(language);
    let mut command = cli_i18n::localized_command(language);
    let matches = match command.try_get_matches_from_mut(args) {
        Ok(matches) => matches,
        Err(error) => error.exit(),
    };
    match cli::Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    }
}

fn main() {
    let cli = parse_cli();
    let config_dir = cli.config_dir.as_deref();
    if let Err(error) = commands::ensure_interactive(&cli.command, atty::is(atty::Stream::Stdin)) {
        std::process::exit(exit_code::exit_code(&error));
    }
    if let cli::Command::Tui = &cli.command {
        run_tui(config_dir);
        return;
    }
    let result: Result<String, aliasmgr_core::error::AliasError> = match &cli.command {
        cli::Command::Add(args) => {
            commands::add(config_dir, args).map(|_| messages::alias_added().to_string())
        }
        cli::Command::Get { name } => commands::get(config_dir, name).map(|value| {
            // `get` keeps its Rust debug representation, but sensitive
            // environment values (PASSWORD/TOKEN/SECRET/API_KEY/APIKEY) are
            // masked so secrets are never printed to stdout or captured logs.
            format!(
                "{:?}",
                aliasmgr_core::transfer::redacted_for_display(&value)
            )
        }),
        cli::Command::List {
            sort,
            desc,
            limit,
            tags,
            format,
        } => commands::list_query(config_dir, sort.as_deref(), *desc, *limit, tags.clone())
            .map(|values| output::alias_rows(&values, format.unwrap_or(cli.format))),
        cli::Command::Remove { name, no_sync, .. } => {
            commands::remove_with_sync(config_dir, name, *no_sync)
                .map(|_| messages::alias_removed().to_string())
        }
        cli::Command::Enable { name, no_sync } => {
            commands::enable_with_sync(config_dir, name, true, *no_sync)
                .map(|_| messages::alias_enabled().to_string())
        }
        cli::Command::Disable { name, no_sync } => {
            commands::enable_with_sync(config_dir, name, false, *no_sync)
                .map(|_| messages::alias_disabled().to_string())
        }
        cli::Command::Update(args) => {
            commands::update(config_dir, args).map(|_| messages::alias_updated().to_string())
        }
        cli::Command::Rename { old, new, no_sync } => {
            commands::rename_with_sync(config_dir, old, new, *no_sync)
                .map(|_| messages::alias_renamed().to_string())
        }
        cli::Command::Find {
            query,
            fuzzy,
            field,
            limit,
            tags,
            format,
        } => commands::find_query(
            config_dir,
            query,
            *fuzzy,
            field.as_deref(),
            *limit,
            tags.clone(),
        )
        .map(|values| output::alias_rows(&values, format.unwrap_or(cli.format))),
        cli::Command::Sync { dry_run } => commands::sync(config_dir, *dry_run),
        cli::Command::Reload { print, shell } => {
            if *print {
                commands::reload_shell(shell.as_deref())
                    .map(|shell| commands::reload_print(config_dir, &shell))
            } else {
                Ok(messages::reload_required().to_string())
            }
        }
        cli::Command::Doctor { format } => match format {
            Some(cli::OutputFormat::Json) => commands::doctor_json(config_dir),
            Some(cli::OutputFormat::Table) => {
                commands::doctor(config_dir).map(|findings| findings.join("\n"))
            }
            None => {
                let interactive = commands::doctor_is_interactive(
                    atty::is(atty::Stream::Stdin),
                    atty::is(atty::Stream::Stdout),
                );
                if interactive {
                    commands::doctor_interactive(config_dir)
                } else {
                    // Non-TTY sessions keep the existing text contract and
                    // never enter raw mode or wait for input.
                    commands::doctor(config_dir).map(|findings| findings.join("\n"))
                }
            }
        },
        cli::Command::Shell {
            command: cli::ShellCommand::Detect,
        } => Ok(format!("{:?}", commands::shell_detect_report(config_dir))),
        cli::Command::Shell {
            command: cli::ShellCommand::Enable { shell },
        } => commands::shell_enable(config_dir, shell)
            .map(|changed| cli_i18n::shell_enabled(cli_i18n::current_language(), shell, changed)),
        cli::Command::Shell {
            command: cli::ShellCommand::Disable { shell },
        } => commands::shell_disable(config_dir, shell)
            .map(|changed| cli_i18n::shell_disabled(cli_i18n::current_language(), shell, changed)),
        cli::Command::Shell {
            command: cli::ShellCommand::Install { shell },
        } => commands::shell_install(config_dir, shell).map(|changed| {
            cli_i18n::shell_loader_installed(cli_i18n::current_language(), shell, changed)
        }),
        cli::Command::Shell {
            command: cli::ShellCommand::Uninstall { shell },
        } => commands::shell_uninstall(config_dir, shell).map(|changed| {
            cli_i18n::shell_loader_removed(cli_i18n::current_language(), shell, changed)
        }),
        cli::Command::Import { file, yes, no_sync } => {
            commands::import_file_with_sync(config_dir, file, *yes, *no_sync).map(|report| {
                for warning in &report.warnings {
                    eprintln!(
                        "{}: {warning}",
                        cli_i18n::warning_prefix(cli_i18n::current_language())
                    );
                }
                commands::import_summary(&report)
            })
        }
        cli::Command::Export { file } => commands::export_file(config_dir, file)
            .map(|_| cli_i18n::exported_to(cli_i18n::current_language(), file)),
        cli::Command::Uninstall { purge_aliases, .. } => {
            commands::uninstall(config_dir, *purge_aliases)
                .map(|_| messages::uninstall_completed().to_string())
        }
        cli::Command::Language { language } => match language {
            Some(requested) => {
                commands::write_language(config_dir, requested.code()).map(|selected| {
                    // Output follows the newly selected language.
                    cli_i18n::set_current_language(selected);
                    cli_i18n::language_set(selected, selected.code())
                })
            }
            None => commands::read_language(config_dir)
                .map(|current| cli_i18n::language_current(current, current.code())),
        },
        cli::Command::Tui => unreachable!("TUI is dispatched before the output-based match"),
    };
    match result {
        Ok(output) => {
            if !cli.quiet {
                println!("{output}");
            }
        }
        Err(error) => {
            eprintln!(
                "{}",
                cli_i18n::error_message(cli_i18n::current_language(), &error)
            );
            std::process::exit(exit_code::exit_code(&error));
        }
    }
}

#[cfg(feature = "tui")]
fn run_tui(config_dir: Option<&str>) {
    let result = aliasmgr_tui::run(config_dir.map(std::path::PathBuf::from));
    match result {
        Ok(()) => {}
        Err(error) => {
            eprintln!(
                "{}",
                cli_i18n::error_message(cli_i18n::current_language(), &error)
            );
            std::process::exit(exit_code::exit_code(&error));
        }
    }
}

#[cfg(not(feature = "tui"))]
fn run_tui(_config_dir: Option<&str>) {
    let language = cli_i18n::current_language();
    let error =
        aliasmgr_core::error::AliasError::Config(cli_i18n::tui_not_compiled(language).into());
    eprintln!("{}", cli_i18n::error_message(language, &error));
    std::process::exit(exit_code::exit_code(&error));
}
