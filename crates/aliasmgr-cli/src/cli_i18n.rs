//! Language mode and CLI localization.
//!
//! `runtime.language` in the shared `config.toml` is the single source of
//! truth (scheme B). Before clap parses argv we scan raw arguments for
//! `--config-dir`, fall back to `ALIASMGR_CONFIG_DIR`/the platform default,
//! read the configuration permissively, and select one of two language packs:
//! English (default) or Chinese.
//!
//! Help text is localized by walking the clap command tree that the derive
//! macros built and overriding presentation strings by stable command path and
//! argument id. Command/argument ids, value parsers and parse behavior never
//! change; only `about`/`long_about`/`after_help`, argument help, value names,
//! headings and default/possible-value presentation do.
//!
//! English help strings remain the authoritative derive attributes in
//! `cli.rs` (the default pack); the Chinese overrides in this module are keyed
//! by the same stable command path and argument id. Message and error tables
//! hold both `en` and `zh` values side by side, so no locale-specific user
//! text is scattered through the command implementations.

use aliasmgr_core::{
    config::AppPaths,
    doctor::{DoctorFinding, STALE_ACTION_MANUAL, STALE_ACTION_SYNC},
    error::AliasError,
    model::ShellKind,
};
use clap::{Command, CommandFactory};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliLanguage {
    En,
    Zh,
}

impl CliLanguage {
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Zh => "zh",
        }
    }

    pub const fn is_zh(self) -> bool {
        matches!(self, Self::Zh)
    }
}

/// Strict parser for explicit user input (`aliasmgr language ...`). Invalid
/// values are rejected rather than silently defaulted.
pub fn parse_language(value: &str) -> Option<CliLanguage> {
    match value.trim() {
        "en" => Some(CliLanguage::En),
        "zh" => Some(CliLanguage::Zh),
        _ => None,
    }
}

/// Permissive normalizer for persisted or detected values: unknown values
/// resolve to English, matching the shared core default.
pub fn normalize_language(value: &str) -> CliLanguage {
    parse_language(value).unwrap_or(CliLanguage::En)
}

static CURRENT_LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn current_language() -> CliLanguage {
    if CURRENT_LANGUAGE.load(Ordering::Relaxed) == 1 {
        CliLanguage::Zh
    } else {
        CliLanguage::En
    }
}

/// Called once by the binary after pre-parse detection (and again when the
/// `language` command changes the mode). Library tests keep the English default.
pub fn set_current_language(language: CliLanguage) {
    CURRENT_LANGUAGE.store(u8::from(language == CliLanguage::Zh), Ordering::Relaxed);
}

fn config_dir_from_raw_args(args: &[OsString]) -> Option<PathBuf> {
    let mut found = None;
    let mut index = 1; // skip argv[0]
    while index < args.len() {
        let arg = &args[index];
        let text = arg.to_string_lossy();
        if text == "--config-dir" {
            if let Some(value) = args.get(index + 1) {
                found = Some(PathBuf::from(value));
                index += 2;
                continue;
            }
        } else if let Some(value) = text.strip_prefix("--config-dir=") {
            // Lossy conversion only affects this pre-parse help-language
            // attempt. clap's `Cli.config_dir` field is a `String`, so a
            // non-UTF-8 `--config-dir` is ultimately a clap invalid-UTF-8
            // usage error (exit 2) before any command runs.
            found = Some(PathBuf::from(value));
        }
        index += 1;
    }
    found
}

/// Determines the language pack before clap parses:
/// explicit `--config-dir` (last occurrence wins), then
/// `ALIASMGR_CONFIG_DIR`/platform default through `AppPaths::discover`, then a
/// permissive config read. Any read/parse error falls back to English.
pub fn detect_language_from_args(args: &[OsString]) -> CliLanguage {
    let explicit = config_dir_from_raw_args(args);
    let paths = AppPaths::discover(explicit.as_deref());
    match paths.load_config() {
        Ok(config) => normalize_language(&config.runtime.language),
        Err(_) => CliLanguage::En,
    }
}

pub fn localized_command(language: CliLanguage) -> Command {
    let mut command = crate::cli::Cli::command();
    // Build first so clap materializes the auto-generated `help` subcommand
    // and argument metadata (defaults, possible values, value arity) that the
    // localization walk inspects.
    command.build();
    match language {
        CliLanguage::En => command,
        CliLanguage::Zh => localize_command_zh(command, "aliasmgr"),
    }
}

const ZH_HELP_TEMPLATE: &str =
    "{before-help}{about-with-newline}\n用法: {usage}\n\n{all-args}{after-help}";

fn localize_command_zh(command: Command, path: &str) -> Command {
    let mut command = command;
    if let Some(text) = command_zh(path) {
        command = command
            .about(text.about)
            .long_about(text.long_about)
            .help_template(ZH_HELP_TEMPLATE)
            .subcommand_help_heading("命令")
            .subcommand_value_name("命令");
        if let Some(after_help) = text.after_help {
            command = command.after_help(after_help);
        }
    }
    let arg_ids = command
        .get_arguments()
        .map(|arg| arg.get_id().as_str().to_owned())
        .collect::<Vec<_>>();
    for arg_id in arg_ids {
        let (positional, has_default, has_possible) = command
            .get_arguments()
            .find(|arg| arg.get_id().as_str() == arg_id)
            .map(|arg| {
                let takes_values = arg
                    .get_num_args()
                    .map(|range| range.takes_values())
                    .unwrap_or(false);
                (
                    arg.is_positional(),
                    !arg.get_default_values().is_empty(),
                    takes_values
                        && arg_id != "help"
                        && arg_id != "version"
                        && !arg.get_possible_values().is_empty(),
                )
            })
            .unwrap_or((false, false, false));
        let localized = match arg_id.as_str() {
            "help" => Some(("打印帮助", None)),
            "version" => Some(("打印版本", None)),
            _ => zh_arg(path, &arg_id),
        };
        command = command.mut_arg(&arg_id, |arg| {
            let mut arg = arg.help_heading(if positional { "参数" } else { "选项" });
            if let Some((help, value_name)) = localized {
                arg = arg.help(help).long_help(help);
                if let Some(value_name) = value_name {
                    arg = arg.value_name(value_name);
                }
            }
            // The Chinese help text above already contains the complete
            // localized value list/descriptions and default; suppress clap's
            // compile-time English markers so they are not duplicated.
            if has_default {
                arg = arg.hide_default_value(true);
            }
            if has_possible {
                arg = arg.hide_possible_values(true);
            }
            arg
        });
    }
    let subcommands = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_owned())
        .collect::<Vec<_>>();
    for subcommand in subcommands {
        let sub_path = format!("{path} {subcommand}");
        command = command.mut_subcommand(&subcommand, |sub| localize_command_zh(sub, &sub_path));
    }
    command
}

struct CommandZh {
    about: &'static str,
    long_about: &'static str,
    after_help: Option<&'static str>,
}

/// clap mirrors the whole subcommand tree under each auto-generated `help`
/// subcommand for completion/help-topic lookup. Those mirrored nodes are
/// presentation copies of the real topic, so they reuse the topic's strings.
fn help_topic_path(path: &str) -> Option<String> {
    let (before, after) = path.split_once(" help ")?;
    Some(format!("{before} {after}"))
}

fn command_zh(path: &str) -> Option<CommandZh> {
    if let Some(topic) = help_topic_path(path) {
        return command_zh(&topic);
    }
    let text = match path {
        "aliasmgr" => CommandZh {
            about: "跨平台命令别名管理器",
            long_about: "Alias Manager 将命令别名保存在一个 SQLite 数据库中，并为 Bash、Zsh、PowerShell 5.1 和 PowerShell 7 生成自包含的定义文件。\n\nCLI、GUI 与 TUI 共享同一配置根和数据库。生成文件是派生数据：`sync` 会重建它们，每个 Shell 配置中的标记 loader 块会在新 Shell 启动时加载该文件。已打开的 Shell 必须显式 reload。",
            after_help: Some("首次使用:\n  aliasmgr doctor\n\nDoctor 会检测所有受支持的 Shell，让你启用它们、安装标记 loader 块并同步。没有单独的 setup 命令。之后 add/update/remove/enable/disable/rename 会自动同步受影响的 Shell；使用 --no-sync 跳过。\n\n示例:\n  aliasmgr add gs --exec git --arg status --shell bash --tag git\n  aliasmgr list\n  aliasmgr sync\n  aliasmgr reload --print --shell bash\n  aliasmgr doctor\n\n运行 `aliasmgr help <COMMAND>` 或 `aliasmgr <COMMAND> --help` 查看详细用法与示例。"),
        },
        "aliasmgr add" => CommandZh {
            about: "创建新别名",
            long_about: "创建新的别名记录。可执行文件及其固定参数分开存储，并以结构化 argv 数组执行；生成的 Shell 包装器从不求值单条命令字符串。\n\n默认转发用户参数。使用 --no-pass-args 丢弃它们，或在固定参数中放置 {{args}} 选择插入点。`{{{{args}}}}` 渲染字面文本 {{args}}。\n\n保存前，每个目标 Shell 必须已启用且 loader 块有效。运行 `aliasmgr doctor` 启用 Shell 并安装集成。使用 --allow-missing-loader 仍然保存（会警告），或使用 --no-sync 跳过保存后的自动同步。",
            after_help: Some("示例:\n  aliasmgr add gs --exec git --arg status --shell bash --tag git\n  aliasmgr add py --exec python3 --arg script.py --shell zsh --description \"运行脚本\"\n  aliasmgr add rmwork --exec rm --restrict whitelist --restrict-path /tmp/work\n\n目标类型只是分类元数据。要运行 `python test.py`，请传入 --exec python 和 --arg test.py；不要把 `python test.py` 放进 --exec。\n\n首次使用：先运行 `aliasmgr doctor` 启用你使用的 Shell。"),
        },
        "aliasmgr remove" => CommandZh {
            about: "删除别名并退役其生成名称",
            long_about: "删除别名记录。会为别名针对的每个 Shell 记录墓碑，使下一次同步从这些 Shell 中移除受管定义。除非传入 --no-sync，否则这些 Shell 会自动同步。",
            after_help: Some("示例:\n  aliasmgr remove gs --yes\n  aliasmgr remove gs"),
        },
        "aliasmgr update" => CommandZh {
            about: "更新现有别名的字段",
            long_about: "更新现有别名。只有传入的字段会改变；省略的字段保留存储值。传入 --arg、--shell 或 --tag 会替换该集合的全部内容。--env 会将键合并到现有环境变量映射。\n\n从记录中移除某个 Shell 会为该 Shell 退役别名名称，使下一次同步清理它。\n\n每个结果目标 Shell 必须已启用且 loader 块有效；运行 `aliasmgr doctor` 修复集成，或传入 --allow-missing-loader 仍然保存。除非传入 --no-sync，否则受影响的 Shell 会自动同步。",
            after_help: Some("示例:\n  aliasmgr update gs --arg status --arg --short\n  aliasmgr update gs --shell bash --shell zsh\n  aliasmgr update gs --clear-restriction\n  aliasmgr update gs --restrict blacklist --restrict-path /tmp/work"),
        },
        "aliasmgr rename" => CommandZh {
            about: "重命名别名",
            long_about: "重命名别名，并为每个绑定的 Shell 退役旧名称。下一次同步会移除旧受管定义并写入新定义；除非传入 --no-sync，否则绑定的 Shell 会自动同步。",
            after_help: Some("示例:\n  aliasmgr rename gs git-status"),
        },
        "aliasmgr get" => CommandZh {
            about: "打印一条已存储的别名记录",
            long_about: "打印一条别名的存储记录，包括其 Shell、固定参数、环境变量、标签和限制。无论 --format 为何，输出都是 Rust debug 表示。",
            after_help: Some("示例:\n  aliasmgr get gs"),
        },
        "aliasmgr find" => CommandZh {
            about: "搜索别名",
            long_about: "按名称、目标、描述、标签、Shell 或目标类型搜索别名。即使不使用 --fuzzy，精确、前缀和子串匹配仍会计分；--fuzzy 额外启用子序列匹配。",
            after_help: Some("示例:\n  aliasmgr find git\n  aliasmgr find status --field target --limit 10\n  aliasmgr find work --tag git --tag daily\n  aliasmgr find gs --fuzzy --format json"),
        },
        "aliasmgr tui" => CommandZh {
            about: "启动交互式终端 UI",
            long_about: "启动统一的交互式终端 UI，用于浏览、创建、编辑、重命名、启用/禁用和删除别名，预览生成的 Shell 内容，同步并运行 Doctor。\n\nTUI 与非交互命令使用相同的 SQLite 数据库、校验、同步、doctor 与 loader 代码。它从不自动 reload 当前 Shell。它需要交互式终端；在管道或非 TTY 会话中会以明确错误退出。\n\n如果 aliasmgr 未启用默认 `tui` feature 构建，此命令会报告 TUI 支持未编译并返回非零退出码。",
            after_help: Some("示例:\n  aliasmgr tui\n  aliasmgr --config-dir /tmp/aliasmgr-demo tui"),
        },
        "aliasmgr list" => CommandZh {
            about: "列出已存储的别名",
            long_about: "列出已存储的别名，可选排序、限制数量或按标签过滤。表格输出会将显示值中的控制字符替换，使特制值无法破坏列或注入终端序列。--format json 输出列表行字段，而不是完整记录转储。",
            after_help: Some("示例:\n  aliasmgr list\n  aliasmgr list --sort updated_at --desc --limit 20\n  aliasmgr list --tag git --format json"),
        },
        "aliasmgr enable" => CommandZh {
            about: "启用别名",
            long_about: "重新启用已禁用的别名。已禁用的别名仍保存在数据库中，但不会写入生成的定义文件。除非传入 --no-sync，否则绑定的 Shell 会自动同步。",
            after_help: Some("示例:\n  aliasmgr enable gs"),
        },
        "aliasmgr disable" => CommandZh {
            about: "禁用别名",
            long_about: "禁用别名但不删除。它仍保留在数据库和导出中，但在重新启用并同步之前不会写入生成的定义文件。除非传入 --no-sync，否则绑定的 Shell 会自动同步。",
            after_help: Some("示例:\n  aliasmgr disable gs"),
        },
        "aliasmgr sync" => CommandZh {
            about: "生成 Shell 定义文件",
            long_about: "为每个被别名引用或持有墓碑名称的 Shell 生成定义文件。修订号为 max(别名修订, 墓碑修订, 1)，因此删除不会让修订号倒退。每个文件在加锁、备份和语法检查后，通过临时文件与原子重命名写入。\n\n文件写入 <config-root>/generated/。已打开的 Shell 不会更新：请执行 `aliasmgr reload --print` 给出的 reload 命令，或打开一个配置了 loader 块的新 Shell。",
            after_help: Some("示例:\n  aliasmgr sync\n  aliasmgr sync --dry-run\n  aliasmgr --config-dir /tmp/aliasmgr sync\n\n同步后重新加载当前 Shell:\n  aliasmgr reload --print --shell bash\n  aliasmgr reload --print --shell powershell7"),
        },
        "aliasmgr reload" => CommandZh {
            about: "显示如何在当前 Shell 中重新加载生成的别名",
            long_about: "不带 --print 时，提醒用户子进程无法更新已打开的父 Shell。带 --print 时，打印在当前会话中 source 生成文件的 Shell 专用命令。\n\nPowerShell 命令开头的 `.` 是点源运算符（在当前会话中运行文件），不是标点。Bash 与 Zsh 使用 `source`。重新加载不会修改数据库。新 Shell 会通过 loader 块自动加载该文件。",
            after_help: Some("示例:\n  aliasmgr reload\n  aliasmgr reload --print --shell bash\n  aliasmgr reload --print --shell zsh\n  aliasmgr reload --print --shell powershell5\n  aliasmgr reload --print --shell powershell7\n\n在 PowerShell 中，开头的 `.` 是点源运算符:\n  . 'C:\\Users\\me\\alias-manager\\generated\\powershell7.ps1'"),
        },
        "aliasmgr doctor" => CommandZh {
            about: "检查配置、生成文件和 loader",
            long_about: "报告缺失的数据库、缺失或过期的生成文件、同步错误、缺失的 loader 块、校验和不匹配以及文件系统可靠性警告。Doctor 默认只读：不会修复任何内容。使用 `sync` 和 `shell install` 处理发现的问题。\n\n当 stdin 和 stdout 都是 TTY 时，doctor 打开交互式 Shell 集成界面：列出全部四个受支持的 Shell、检测安装路径，并允许你在明确预览后启用 Shell 和安装 loader 块。按 Space 选择，Enter 预览/应用，`r` 重新扫描，`q` 退出。非交互会话保留文本报告；`--format json` 强制机器可读输出且绝不进入交互界面。没有单独的 setup 命令。",
            after_help: Some("示例:\n  aliasmgr doctor\n  aliasmgr doctor --format json\n\n然后为已启用的 Shell 添加别名；受影响的 Shell 会自动同步。"),
        },
        "aliasmgr shell" => CommandZh {
            about: "检测或管理 Shell 集成",
            long_about: "检查检测到的 Shell，并在 Shell 配置文件中安装或移除标记的 Alias Manager loader 块。安装只编辑标记块、创建备份，并遵守配置的 RC 保留上限。",
            after_help: Some("示例:\n  aliasmgr shell detect\n  aliasmgr shell install powershell7\n  aliasmgr shell uninstall bash"),
        },
        "aliasmgr shell detect" => CommandZh {
            about: "报告检测到的 Shell",
            long_about: "报告 Alias Manager 为当前进程检测到哪个 Shell 以及原因（显式设置、父进程、SHELL 环境变量、登录 Shell 或已安装的回退项）。",
            after_help: Some("示例:\n  aliasmgr shell detect"),
        },
        "aliasmgr shell enable" => CommandZh {
            about: "标记 Shell 为已启用集成",
            long_about: "持久化用户集成某个 Shell 的意图。这只写入 `shells.enabled`，不会安装 loader 块。使用 `aliasmgr shell install <SHELL>`（同时启用）或 `aliasmgr doctor` 安装集成。幂等：已启用的 Shell 会成功且不改变 `shells.enabled`。",
            after_help: Some("示例:\n  aliasmgr shell enable bash\n  aliasmgr shell enable powershell7"),
        },
        "aliasmgr shell disable" => CommandZh {
            about: "标记 Shell 为已禁用集成",
            long_about: "从 `shells.enabled` 中移除 Shell。这只改变持久化意图，不会移除现有 loader 块（请使用 `aliasmgr shell uninstall <SHELL>`）。幂等：已禁用的 Shell 会成功且不改变 `shells.enabled`。禁用还会把检测到的可执行文件记录到 `shells.seen`，因此启动提示不会立即再次建议启用同一 Shell。",
            after_help: Some("示例:\n  aliasmgr shell disable zsh"),
        },
        "aliasmgr shell install" => CommandZh {
            about: "在 Shell 配置文件中安装 loader 块",
            long_about: "为一个 Shell 的配置文件安装标记的 Alias Manager loader 块，并将该 Shell 持久化到 `shells.enabled`（显式安装意味着启用）。该块仅在生成文件存在时加载它，因此缺失文件不会破坏配置启动。配置的 profile 路径会覆盖平台默认值；写入会创建备份并遵守 RC 保留上限。相对的 profile 配置路径属于配置错误。",
            after_help: Some("示例:\n  aliasmgr shell install bash\n  aliasmgr shell install powershell7\n\nPowerShell 5.1 在非 Windows 平台不存在，会返回退出码 12。\n这是为 `add`/`update` 准备 Shell 的非交互方式。"),
        },
        "aliasmgr shell uninstall" => CommandZh {
            about: "从 Shell 配置文件中移除 loader 块",
            long_about: "从一个 Shell 配置文件中移除标记的 Alias Manager loader 块，并从 `shells.enabled` 中移除该 Shell（显式卸载意味着禁用）。只移除标记块；无关的配置内容会保留。缺失的块是成功的空操作。",
            after_help: Some("示例:\n  aliasmgr shell uninstall bash"),
        },
        "aliasmgr import" => CommandZh {
            about: "从 JSON 或 TOML 导入别名",
            long_about: "读取 JSON 或 TOML 导出文件，用与 `add` 相同的规则校验每个候选项，并预览或持久化接受的记录。不带 --yes 时只预览：以只读方式打开数据库且不写入任何内容。带 --yes 时接受的记录会原子持久化。无效记录会被跳过并警告，绝不会持久化。",
            after_help: Some("示例:\n  aliasmgr import aliases.json\n  aliasmgr import aliases.toml --yes"),
        },
        "aliasmgr export" => CommandZh {
            about: "将别名导出为 JSON 或 TOML",
            long_about: "将所有别名写入 JSON（默认）或 TOML 文件。敏感环境变量键（PASSWORD、TOKEN、SECRET、API_KEY、APIKEY）不会出现在导出中。同一信封可在所有受支持的 Shell 上导入。",
            after_help: Some("示例:\n  aliasmgr export aliases.json\n  aliasmgr export aliases.toml"),
        },
        "aliasmgr uninstall" => CommandZh {
            about: "移除 Alias Manager 的 loader 块并可选移除数据",
            long_about: "先从已配置的 Shell 配置文件中移除标记 loader 块，然后保留数据库和生成文件（默认，也可用 --retain 显式指定），或使用 --purge-aliases 清除它们。被引用的目标文件、备份和 config.toml 绝不会删除。在非交互进程中清除需要 --yes。",
            after_help: Some("示例:\n  aliasmgr uninstall\n  aliasmgr uninstall --retain --yes\n  aliasmgr uninstall --purge-aliases --yes"),
        },
        "aliasmgr language" => CommandZh {
            about: "显示或设置共享的界面语言",
            long_about: "不带参数时打印共享 `config.toml` 中 `runtime.language` 的当前值。传入 `en` 或 `zh` 时设置并原子保存该值；CLI、GUI 与 TUI 共用同一模式，但各自的语言包可以不同。\n\n设置后会按所选语言输出确认消息。该命令只写共享配置，不写环境变量或注册表。",
            after_help: Some("示例:\n  aliasmgr language\n  aliasmgr language zh\n  aliasmgr --config-dir /tmp/aliasmgr-demo language en"),
        },
        "aliasmgr help" => CommandZh {
            about: "打印此帮助或给定子命令的帮助",
            long_about: "打印此帮助或给定子命令的详细帮助。",
            after_help: None,
        },
        path if path.ends_with(" help") => CommandZh {
            about: "打印此帮助或给定子命令的帮助",
            long_about: "打印此帮助或给定子命令的详细帮助。",
            after_help: None,
        },
        _ => return None,
    };
    Some(text)
}

// Clap's derived `ValueEnum` help and `[default: ...]` markers are compile-time
// English. In the Chinese pack the auto-generated markers are suppressed and
// each enum argument carries these complete localized lines instead: every
// valid value, its description, and the default where one exists.
const ZH_FORMAT_HELP: &str =
    "list 和 find 的输出格式。可选值: table（人类可读表格）、json（机器可读 JSON）。默认: table。";
const ZH_DOCTOR_FORMAT_HELP: &str =
    "输出格式。可选值: table（文本报告）、json（机器可读 JSON）；传入后禁用交互界面。";
const ZH_COMMAND_FORMAT_HELP: &str =
    "此命令的输出格式（覆盖全局 --format）。可选值: table（人类可读表格）、json（机器可读 JSON）。默认: table。";
const ZH_RESTRICT_HELP: &str = "按目录限制执行。可选值: whitelist（仅允许在列出的目录内执行）、blacklist（拒绝在列出的目录内执行）。需要 --restrict-path。";
const ZH_UPDATE_RESTRICT_HELP: &str = "更改限制模式。可选值: whitelist（仅允许在列出的目录内执行）、blacklist（拒绝在列出的目录内执行）。除非同时传入 --restrict-path，否则保留现有路径。";
const ZH_TARGET_TYPE_HELP: &str = "目标类型元数据。可选值: native_executable（直接运行可执行文件，默认）、python_script（分类为 Python；仍直接运行可执行文件）、powershell_script（分类为 PowerShell；仍直接运行可执行文件）、batch（运行 .bat/.cmd 目标，并增加元字符检查）、shell_script（分类为 Shell 脚本；仍直接运行可执行文件）、java_jar（分类为 Java JAR；仍直接运行可执行文件）、cmdlet（分类为 PowerShell cmdlet；仍直接运行可执行文件）、change_directory（切换调用目录而不是运行工具）。";
const ZH_UPDATE_TARGET_TYPE_HELP: &str = "替换目标类型。可选值: native_executable（直接运行可执行文件，默认）、python_script（分类为 Python；仍直接运行可执行文件）、powershell_script（分类为 PowerShell；仍直接运行可执行文件）、batch（运行 .bat/.cmd 目标，并增加元字符检查）、shell_script（分类为 Shell 脚本；仍直接运行可执行文件）、java_jar（分类为 Java JAR；仍直接运行可执行文件）、cmdlet（分类为 PowerShell cmdlet；仍直接运行可执行文件）、change_directory（切换调用目录而不是运行工具）。";
const ZH_PATH_MODE_HELP: &str = "路径模式。可选值: absolute（将可执行文件视为绝对路径或 PATH 查找，默认）、relative_to_working_directory（相对于工作目录解释可执行文件）。";
const ZH_UPDATE_PATH_MODE_HELP: &str = "替换路径模式。可选值: absolute（将可执行文件视为绝对路径或 PATH 查找）、relative_to_working_directory（相对于工作目录解释可执行文件）。";
const ZH_LANGUAGE_ARG_HELP: &str =
    "要设置的语言。可选值: en（English）、zh（中文）；省略则显示当前语言。";

/// Chinese help for one argument. `None` leaves the English text in place.
/// Every localizable argument must have an entry; the help tests enforce this.
fn zh_arg(path: &str, id: &str) -> Option<(&'static str, Option<&'static str>)> {
    if let Some(topic) = help_topic_path(path) {
        return zh_arg(&topic, id);
    }
    let value = match (path, id) {
        ("aliasmgr", "config_dir") => ("配置根目录（优先于 ALIASMGR_CONFIG_DIR）。", Some("路径")),
        ("aliasmgr", "format") => (ZH_FORMAT_HELP, Some("格式")),
        ("aliasmgr", "no_color") => ("禁用彩色输出（当前为保留的空操作）。", None),
        ("aliasmgr", "verbose") => ("输出额外诊断信息（当前为保留的空操作）。", None),
        ("aliasmgr", "quiet") => ("抑制成功输出；错误仍写入 stderr。", None),

        ("aliasmgr add", "name") => (
            "别名名称：以字母或下划线开头；仅允许字母、数字、_、-；最长 64。",
            Some("名称"),
        ),
        ("aliasmgr add", "exec") => ("要执行的程序或命令。不要在此包含参数。", Some("程序")),
        ("aliasmgr add", "args") => (
            "在用户参数之前传入的固定参数；可重复；接受前导连字符。",
            Some("值"),
        ),
        ("aliasmgr add", "shell") => (
            "目标 Shell：bash、zsh、powershell5、powershell7；可重复（默认: bash）。",
            Some("Shell"),
        ),
        ("aliasmgr add", "cwd") => (
            "生成调用时的工作目录，不改变调用者的 Shell。",
            Some("路径"),
        ),
        ("aliasmgr add", "environment") => (
            "为生成调用设置环境变量；可重复。",
            Some("键=值"),
        ),
        ("aliasmgr add", "tags") => ("附加标签；可重复。", Some("标签")),
        ("aliasmgr add", "description") => ("自由格式描述或备注。", Some("文本")),
        ("aliasmgr add", "restrict") => (ZH_RESTRICT_HELP, Some("模式")),
        ("aliasmgr add", "restrict_paths") => (
            "限制用的绝对目录；可重复；需要 --restrict。见 docs/user-guide.md。",
            Some("路径"),
        ),
        ("aliasmgr add", "no_pass_args") => ("不转发用户参数（默认: 转发）。", None),
        ("aliasmgr add", "target_type") => (ZH_TARGET_TYPE_HELP, Some("类型")),
        ("aliasmgr add", "path_mode") => (ZH_PATH_MODE_HELP, Some("模式")),
        ("aliasmgr add", "no_sync") => (
            "保存后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),
        ("aliasmgr add", "allow_missing_loader") => (
            "即使目标 Shell 未启用或 loader 缺失也保存；之后运行 `aliasmgr doctor`。在集成修复前别名不会在该 Shell 生效。",
            None,
        ),

        ("aliasmgr remove", "name") => ("要删除的别名名称。", Some("名称")),
        ("aliasmgr remove", "yes") => ("跳过交互确认提示。", None),
        ("aliasmgr remove", "no_sync") => (
            "删除后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),

        ("aliasmgr update", "name") => ("要更新的别名名称。", Some("名称")),
        ("aliasmgr update", "exec") => (
            "替换可执行文件；省略则保留存储值。",
            Some("程序"),
        ),
        ("aliasmgr update", "args") => (
            "替换整个固定参数列表；可重复；接受前导连字符。",
            Some("值"),
        ),
        ("aliasmgr update", "shell") => (
            "替换 Shell 列表：bash、zsh、powershell5、powershell7；可重复。",
            Some("Shell"),
        ),
        ("aliasmgr update", "cwd") => ("替换工作目录。", Some("路径")),
        ("aliasmgr update", "environment") => (
            "将环境变量合并到已存储的映射；可重复。",
            Some("键=值"),
        ),
        ("aliasmgr update", "tags") => ("替换整个标签列表；可重复。", Some("标签")),
        ("aliasmgr update", "description") => (
            "替换描述；空字符串会清除它。",
            Some("文本"),
        ),
        ("aliasmgr update", "restrict") => (ZH_UPDATE_RESTRICT_HELP, Some("模式")),
        ("aliasmgr update", "restrict_paths") => (
            "替换限制路径列表；可重复；需要已有限制或 --restrict。",
            Some("路径"),
        ),
        ("aliasmgr update", "clear_restriction") => ("完全移除执行限制。", None),
        ("aliasmgr update", "no_pass_args") => ("停止转发用户参数。", None),
        ("aliasmgr update", "pass_args") => ("开始转发用户参数。", None),
        ("aliasmgr update", "target_type") => (ZH_UPDATE_TARGET_TYPE_HELP, Some("类型")),
        ("aliasmgr update", "path_mode") => (ZH_UPDATE_PATH_MODE_HELP, Some("模式")),
        ("aliasmgr update", "no_sync") => (
            "保存后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),
        ("aliasmgr update", "allow_missing_loader") => (
            "即使目标 Shell 未启用或 loader 缺失也保存；之后运行 `aliasmgr doctor`。在集成修复前别名不会在该 Shell 生效。",
            None,
        ),

        ("aliasmgr rename", "old") => ("当前别名名称。", Some("旧名称")),
        ("aliasmgr rename", "new") => ("新别名名称。", Some("新名称")),
        ("aliasmgr rename", "no_sync") => (
            "重命名后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),

        ("aliasmgr get", "name") => ("要打印的别名名称。", Some("名称")),

        ("aliasmgr find", "query") => ("自由文本查询。", Some("查询")),
        ("aliasmgr find", "fuzzy") => ("启用子序列（模糊）匹配。", None),
        ("aliasmgr find", "field") => (
            "搜索字段：all、name、target、description、tags、shells、target_type（默认: all）。",
            Some("字段"),
        ),
        ("aliasmgr find", "limit") => ("最大结果数（默认: 50）。", Some("数量")),
        ("aliasmgr find", "tags") => (
            "仅包含带有此标签的别名；重复传入以 AND 过滤。",
            Some("标签"),
        ),
        ("aliasmgr find", "format") => (ZH_COMMAND_FORMAT_HELP, Some("格式")),

        ("aliasmgr list", "sort") => (
            "按 name、updated_at、created_at、target_type 或 enabled 排序（默认: name）。",
            Some("字段"),
        ),
        ("aliasmgr list", "desc") => ("按降序排序。", None),
        ("aliasmgr list", "limit") => ("最大行数（默认: 50）。", Some("数量")),
        ("aliasmgr list", "tags") => (
            "仅包含带有此标签的别名；重复传入以 AND 过滤。",
            Some("标签"),
        ),
        ("aliasmgr list", "format") => (ZH_COMMAND_FORMAT_HELP, Some("格式")),

        ("aliasmgr enable", "name") => ("要启用的别名名称。", Some("名称")),
        ("aliasmgr enable", "no_sync") => (
            "启用后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),
        ("aliasmgr disable", "name") => ("要禁用的别名名称。", Some("名称")),
        ("aliasmgr disable", "no_sync") => (
            "禁用后不同步受影响的 Shell（覆盖 runtime.auto_sync）。",
            None,
        ),

        ("aliasmgr sync", "dry_run") => (
            "校验输入但不写入任何内容；不创建数据库或生成文件。",
            None,
        ),

        ("aliasmgr reload", "print") => (
            "打印 source/点源 命令而不是提醒。",
            None,
        ),
        ("aliasmgr reload", "shell") => (
            "目标 Shell：bash、zsh、powershell5、powershell7（默认: 检测到的，否则 bash）。",
            Some("Shell"),
        ),

        ("aliasmgr doctor", "format") => (ZH_DOCTOR_FORMAT_HELP, Some("格式")),

        ("aliasmgr shell enable", "shell") => (
            "要启用的 Shell：bash、zsh、powershell5、powershell7。",
            Some("Shell"),
        ),
        ("aliasmgr shell disable", "shell") => (
            "要禁用的 Shell：bash、zsh、powershell5、powershell7。",
            Some("Shell"),
        ),
        ("aliasmgr shell install", "shell") => (
            "要安装 loader 块的 Shell：bash、zsh、powershell5、powershell7。",
            Some("Shell"),
        ),
        ("aliasmgr shell uninstall", "shell") => (
            "要移除 loader 块的 Shell：bash、zsh、powershell5、powershell7。",
            Some("Shell"),
        ),

        ("aliasmgr import", "file") => ("导入文件（.json 或 .toml）。", Some("文件")),
        ("aliasmgr import", "yes") => (
            "持久化接受的记录，而不是只预览。",
            None,
        ),
        ("aliasmgr import", "no_sync") => (
            "配合 --yes 时保存但不同步（覆盖 runtime.auto_sync）。预览从不同步。",
            None,
        ),

        ("aliasmgr export", "file") => (
            "导出文件；.toml 扩展名选择 TOML，其他为 JSON。",
            Some("文件"),
        ),

        ("aliasmgr uninstall", "retain") => (
            "保留数据库和生成文件（默认）；与 --purge-aliases 互斥。",
            None,
        ),
        ("aliasmgr uninstall", "purge_aliases") => (
            "同时删除数据库和生成的定义文件。",
            None,
        ),
        ("aliasmgr uninstall", "yes") => ("跳过清除操作的交互确认提示。", None),

        ("aliasmgr language", "language") => (ZH_LANGUAGE_ARG_HELP, Some("语言")),

        ("aliasmgr help", "command") => (
            "要显示帮助的子命令。",
            Some("命令"),
        ),
        (path, "command") if path.ends_with(" help") => (
            "要显示帮助的子命令。",
            Some("命令"),
        ),

        _ => return None,
    };
    Some(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Msg {
    ReloadRequired,
    NonInteractive,
    AliasAdded,
    AliasRemoved,
    AliasEnabled,
    AliasDisabled,
    AliasUpdated,
    AliasRenamed,
    UninstallCompleted,
    DoctorNoChanges,
}

pub fn msg(language: CliLanguage, key: Msg) -> &'static str {
    match (language, key) {
        (CliLanguage::En, Msg::ReloadRequired) => {
            "The current shell is not updated automatically; run the reload command."
        }
        (CliLanguage::Zh, Msg::ReloadRequired) => {
            "当前已打开的 Shell 不会自动更新，请执行 reload 命令。"
        }
        (CliLanguage::En, Msg::NonInteractive) => {
            "This operation needs interactive confirmation; in a non-interactive environment use --yes."
        }
        (CliLanguage::Zh, Msg::NonInteractive) => {
            "当前操作需要交互确认；非交互环境请使用 --yes。"
        }
        (CliLanguage::En, Msg::AliasAdded) => "Alias added.",
        (CliLanguage::Zh, Msg::AliasAdded) => "别名已添加。",
        (CliLanguage::En, Msg::AliasRemoved) => "Alias removed.",
        (CliLanguage::Zh, Msg::AliasRemoved) => "别名已删除。",
        (CliLanguage::En, Msg::AliasEnabled) => "Alias enabled.",
        (CliLanguage::Zh, Msg::AliasEnabled) => "别名已启用。",
        (CliLanguage::En, Msg::AliasDisabled) => "Alias disabled.",
        (CliLanguage::Zh, Msg::AliasDisabled) => "别名已禁用。",
        (CliLanguage::En, Msg::AliasUpdated) => "Alias updated.",
        (CliLanguage::Zh, Msg::AliasUpdated) => "别名已更新。",
        (CliLanguage::En, Msg::AliasRenamed) => "Alias renamed.",
        (CliLanguage::Zh, Msg::AliasRenamed) => "别名已改名。",
        (CliLanguage::En, Msg::UninstallCompleted) => "Uninstall completed.",
        (CliLanguage::Zh, Msg::UninstallCompleted) => "卸载完成。",
        (CliLanguage::En, Msg::DoctorNoChanges) => "doctor: no changes",
        (CliLanguage::Zh, Msg::DoctorNoChanges) => "doctor: 无变更",
    }
}

pub fn synced_shell_results(language: CliLanguage, count: usize) -> String {
    if language.is_zh() {
        format!("已同步 {count} 个 Shell 结果")
    } else {
        format!("synced {count} shell results")
    }
}

pub fn exported_to(language: CliLanguage, file: &str) -> String {
    if language.is_zh() {
        format!("已导出到 {file}")
    } else {
        format!("exported to {file}")
    }
}

pub fn shell_enabled(language: CliLanguage, shell: &str, changed: bool) -> String {
    match (language.is_zh(), changed) {
        (true, true) => format!("已启用 {shell} 集成"),
        (true, false) => format!("{shell} 集成已启用"),
        (false, true) => format!("Enabled {shell} integration"),
        (false, false) => format!("{shell} integration is already enabled"),
    }
}

pub fn shell_disabled(language: CliLanguage, shell: &str, changed: bool) -> String {
    match (language.is_zh(), changed) {
        (true, true) => format!("已禁用 {shell} 集成"),
        (true, false) => format!("{shell} 集成已禁用"),
        (false, true) => format!("Disabled {shell} integration"),
        (false, false) => format!("{shell} integration is already disabled"),
    }
}

pub fn shell_loader_installed(language: CliLanguage, shell: &str, changed: bool) -> String {
    match (language.is_zh(), changed) {
        (true, true) => format!("已安装 {shell} loader"),
        (true, false) => format!("{shell} loader 已存在"),
        (false, true) => format!("Installed {shell} loader"),
        (false, false) => format!("{shell} loader is already installed"),
    }
}

pub fn shell_loader_removed(language: CliLanguage, shell: &str, changed: bool) -> String {
    match (language.is_zh(), changed) {
        (true, true) => format!("已移除 {shell} loader"),
        (true, false) => format!("{shell} loader 不存在"),
        (false, true) => format!("Removed {shell} loader"),
        (false, false) => format!("{shell} loader is not installed"),
    }
}

pub fn import_summary(
    language: CliLanguage,
    imported: usize,
    skipped: usize,
    unsupported: usize,
    warnings: usize,
) -> String {
    if language.is_zh() {
        format!("已导入={imported} 已跳过={skipped} 不支持={unsupported} 警告={warnings}")
    } else {
        format!(
            "imported={imported} skipped={skipped} unsupported={unsupported} warnings={warnings}"
        )
    }
}

pub fn warning_prefix(language: CliLanguage) -> &'static str {
    if language.is_zh() {
        "警告"
    } else {
        "warning"
    }
}

/// Detail for the `--no-default-features` `tui` rejection. It originates in the
/// CLI binary rather than core, so it follows the selected language mode.
#[cfg_attr(feature = "tui", allow(dead_code))]
pub fn tui_not_compiled(language: CliLanguage) -> &'static str {
    if language.is_zh() {
        "未编译 TUI 支持；请使用默认 `tui` feature 重新构建 aliasmgr"
    } else {
        "TUI support is not compiled in; rebuild aliasmgr with the default `tui` feature"
    }
}

pub fn language_current(language: CliLanguage, code: &str) -> String {
    let label = if code == "zh" { "中文" } else { "English" };
    if language.is_zh() {
        format!("当前语言: {code}（{label}）")
    } else {
        format!("Current language: {code} ({label})")
    }
}

pub fn language_set(language: CliLanguage, code: &str) -> String {
    let label = if code == "zh" { "中文" } else { "English" };
    if language.is_zh() {
        format!("语言已设置为 {code}（{label}）。")
    } else {
        format!("Language set to {code} ({label}).")
    }
}

pub fn unsupported_shell(language: CliLanguage, value: &str) -> String {
    if language.is_zh() {
        format!("不支持的 Shell: {value}")
    } else {
        format!("unsupported shell: {value}")
    }
}

pub fn unsupported_language(language: CliLanguage, value: &str) -> String {
    if language.is_zh() {
        format!("不支持的语言: {value}（应为 zh 或 en）")
    } else {
        format!("unsupported language: {value} (expected zh or en)")
    }
}

pub fn invalid_environment(language: CliLanguage, value: &str, empty_key: bool) -> String {
    match (language.is_zh(), empty_key) {
        (true, false) => format!("无效的环境变量项（应为 KEY=VALUE）：{value}"),
        (true, true) => format!("无效的环境变量项（键为空）：{value}"),
        (false, false) => format!("invalid environment entry (expected KEY=VALUE): {value}"),
        (false, true) => format!("invalid environment entry (empty key): {value}"),
    }
}

pub fn restrict_error(language: CliLanguage, key: RestrictError) -> &'static str {
    match (language, key) {
        (CliLanguage::En, RestrictError::RequiresPath) => {
            "--restrict requires at least one --restrict-path"
        }
        (CliLanguage::Zh, RestrictError::RequiresPath) => "--restrict 需要至少一个 --restrict-path",
        (CliLanguage::En, RestrictError::PathRequiresRestrict) => {
            "--restrict-path requires --restrict"
        }
        (CliLanguage::Zh, RestrictError::PathRequiresRestrict) => "--restrict-path 需要 --restrict",
        (CliLanguage::En, RestrictError::RequiresPathWhenNoRestriction) => {
            "--restrict requires at least one --restrict-path when no restriction exists"
        }
        (CliLanguage::Zh, RestrictError::RequiresPathWhenNoRestriction) => {
            "当前没有限制时，--restrict 需要至少一个 --restrict-path"
        }
        (CliLanguage::En, RestrictError::PathRequiresExisting) => {
            "--restrict-path requires an existing restriction; pass --restrict as well"
        }
        (CliLanguage::Zh, RestrictError::PathRequiresExisting) => {
            "--restrict-path 需要已有限制；请同时传入 --restrict"
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestrictError {
    RequiresPath,
    PathRequiresRestrict,
    RequiresPathWhenNoRestriction,
    PathRequiresExisting,
}

pub fn unsupported_search_field(language: CliLanguage, value: &str) -> String {
    if language.is_zh() {
        format!("不支持的搜索字段: {value}")
    } else {
        format!("unsupported search field: {value}")
    }
}

pub fn unsupported_sort_field(language: CliLanguage, value: &str) -> String {
    if language.is_zh() {
        format!("不支持的排序字段: {value}")
    } else {
        format!("unsupported sort field: {value}")
    }
}

pub fn preflight_warning(language: CliLanguage, detail: &str) -> String {
    if language.is_zh() {
        format!("警告：已保存到数据库，但别名尚不会生效：{detail}。请运行 `aliasmgr doctor`。")
    } else {
        format!(
            "warning: saving to the database, but the alias will not take effect yet: {detail}. Run `aliasmgr doctor`."
        )
    }
}

pub fn shell_not_ready(language: CliLanguage, detail: &str) -> String {
    if language.is_zh() {
        format!(
            "{detail}。运行 `aliasmgr doctor` 启用 Shell 并安装集成，或传入 --allow-missing-loader 仍然保存。"
        )
    } else {
        format!(
            "{detail}. Run `aliasmgr doctor` to enable shells and install integration, or pass --allow-missing-loader to save anyway."
        )
    }
}

pub fn partial_sync_config_unreadable(language: CliLanguage, error: &AliasError) -> String {
    if language.is_zh() {
        format!("数据库更改已保存，但无法读取配置：{error}")
    } else {
        format!("database changes were saved, but the configuration could not be read: {error}")
    }
}

pub fn partial_sync_failed(language: CliLanguage, error: &AliasError) -> String {
    if language.is_zh() {
        format!(
            "数据库更改已保存，但同步失败：{error}。请运行 `aliasmgr sync` 或 `aliasmgr doctor`。"
        )
    } else {
        format!(
            "database changes were saved, but sync failed: {error}. Run `aliasmgr sync` or `aliasmgr doctor`."
        )
    }
}

pub fn partial_sync_shells(language: CliLanguage, failures: &str) -> String {
    if language.is_zh() {
        format!(
            "数据库更改已保存，但以下 Shell 同步失败：{failures}。请运行 `aliasmgr sync` 或 `aliasmgr doctor`。"
        )
    } else {
        format!(
            "database changes were saved, but these shells failed to sync: {failures}. Run `aliasmgr sync` or `aliasmgr doctor`."
        )
    }
}

pub fn import_config_unreadable(language: CliLanguage, error: &AliasError) -> String {
    if language.is_zh() {
        format!("导入记录已保存，但无法读取配置：{error}")
    } else {
        format!("imported records were saved, but the configuration could not be read: {error}")
    }
}

pub fn import_sync_failed(language: CliLanguage, error: &AliasError) -> String {
    if language.is_zh() {
        format!(
            "导入记录已保存，但同步失败：{error}。请运行 `aliasmgr sync` 或 `aliasmgr doctor`。"
        )
    } else {
        format!(
            "imported records were saved, but sync failed: {error}. Run `aliasmgr sync` or `aliasmgr doctor`."
        )
    }
}

pub fn import_sync_shells(language: CliLanguage, failures: &str) -> String {
    if language.is_zh() {
        format!(
            "导入记录已保存，但以下 Shell 同步失败：{failures}。请运行 `aliasmgr sync` 或 `aliasmgr doctor`。"
        )
    } else {
        format!(
            "imported records were saved, but these shells failed to sync: {failures}. Run `aliasmgr sync` or `aliasmgr doctor`."
        )
    }
}

fn doctor_shell_name(shell: &ShellKind) -> &'static str {
    match shell {
        ShellKind::Bash => "Bash",
        ShellKind::Zsh => "Zsh",
        ShellKind::PowerShell5 => "PowerShell 5.1",
        ShellKind::PowerShell7 => "PowerShell 7",
        ShellKind::Fish => "Fish",
        ShellKind::PosixSh => "POSIX sh",
    }
}

/// Localized headline for a Doctor finding. English mode maps the stable
/// finding code so `doctor` and `doctor --format json` follow the configured
/// language instead of leaking the core's Chinese fallback text; Chinese mode
/// keeps the core wording unchanged.
pub fn doctor_finding_message(language: CliLanguage, finding: &DoctorFinding) -> String {
    if language.is_zh() {
        return finding.message.clone();
    }
    let shell = finding
        .shell
        .as_ref()
        .map(doctor_shell_name)
        .unwrap_or("Global");
    match finding.code {
        "database_missing" => "Database file is missing".into(),
        "generated_missing" => format!("Generated file missing: {shell}"),
        "generated_unreadable" => format!("Generated file unreadable: {shell}"),
        "generated_modified" => format!("Generated file modified: {shell}"),
        "render_failed" => format!("Failed to render expected content: {shell}"),
        "sync_failed" => format!("Sync failed for {shell}"),
        "loader_missing" => format!("Loader block not installed for {shell}"),
        "loader_unsupported" => format!(
            "Shell {shell} is not installed; no profile target is available on this platform"
        ),
        "loader_unsafe" => format!("Shell {shell} loader block markers are invalid"),
        "loader_permission" => format!("Shell {shell} profile access denied"),
        "loader_io" => format!("Shell {shell} profile read failed"),
        "loader_unreadable" => format!("Shell {shell} profile unreadable"),
        "config_invalid" => "Configuration file is invalid".into(),
        "loader_shared_path" => {
            "Shell profile path is shared by multiple shells and can only load part of the generated files"
                .into()
        }
        "stale" => format!("Generated file for {shell} is out of date"),
        "unreliable_filesystem" => "Filesystem reliability cannot be established".into(),
        "executable_override_missing" => {
            format!("Shell {shell} executable override path does not exist")
        }
        "executable_override_not_executable" => {
            format!("Shell {shell} executable override path is not executable")
        }
        "legacy_loader_block" => {
            format!("Shell {shell} old profile path still contains an Alias Manager marker block")
        }
        _ => finding.message.clone(),
    }
}

/// Localized suggested action for a Doctor finding (English mapping; Chinese
/// keeps the core action text).
pub fn doctor_finding_action(language: CliLanguage, finding: &DoctorFinding) -> Option<String> {
    let action = finding.action.as_ref()?;
    if language.is_zh() {
        return Some(action.clone());
    }
    if finding.code == "stale" {
        return Some(if action == STALE_ACTION_SYNC {
            "Run sync".into()
        } else if action == STALE_ACTION_MANUAL {
            "This shell has no aliases; delete its generated file manually, or create an alias and sync again".into()
        } else {
            action.clone()
        });
    }
    let mapped = match finding.code {
        "database_missing" => "Create or choose a config directory",
        "generated_missing" | "generated_unreadable" | "generated_modified" | "stale" => {
            "Run sync for this shell"
        }
        "sync_failed" | "render_failed" => "Check the error detail, then run sync again",
        "loader_missing" => "Reinstall shell integration",
        "loader_unsafe" => "Fix the Alias Manager markers, then retry",
        "loader_permission" => "Fix the shell profile permissions, then retry",
        "loader_io" | "loader_unreadable" => "Check that the shell profile is readable, then retry",
        "config_invalid" => "Fix config.toml, then retry",
        "loader_shared_path" => "Configure a distinct profile path for each shell",
        "loader_unsupported" => {
            "Install this shell on this platform, or disable it in Shell integration settings"
        }
        "unreliable_filesystem" => "Move the config directory to a local disk",
        "executable_override_missing" => {
            "Fix or clear the shells.executables override in config.toml"
        }
        "executable_override_not_executable" => {
            "Fix file permissions or clear the shells.executables override in config.toml"
        }
        "legacy_loader_block" => {
            "Run aliasmgr uninstall, or use GUI Settings > Danger zone > Uninstall, to remove the old marker block"
        }
        _ => return Some(action.clone()),
    };
    Some(mapped.into())
}

/// Formats an `AliasError` for stderr. English keeps the core `Display` text
/// unchanged (wrapped in `error:` only where the caller already did). Chinese
/// translates the category and keeps payload detail (which may come from core)
/// verbatim. Exit codes always come from the original error, never this text.
pub fn error_message(language: CliLanguage, error: &AliasError) -> String {
    if !language.is_zh() {
        return error.to_string();
    }
    match error {
        AliasError::InvalidAliasName => "别名名称无效".into(),
        AliasError::InvalidAliasRecord(detail) => format!("别名记录无效: {detail}"),
        AliasError::InvalidArgTemplate => "参数模板无效".into(),
        AliasError::AdvancedModeUnsupported => "不支持高级 Shell 模式".into(),
        AliasError::AliasConflict(detail) => format!("别名冲突: {detail}"),
        AliasError::ExactNameConflict(detail) => format!("精确别名名称已存在: {detail}"),
        AliasError::CaseFoldConflict(detail) => format!("PowerShell 大小写折叠别名冲突: {detail}"),
        AliasError::ChecksumMismatch => "校验和不匹配".into(),
        AliasError::NameReserved => "名称为保留名称".into(),
        AliasError::TargetMissing(detail) => format!("目标不存在: {detail}"),
        AliasError::NotFound(detail) => format!("别名不存在: {detail}"),
        AliasError::ConfirmationRequired => "需要确认：此操作需要交互式确认".into(),
        AliasError::SchemaTooNew => "数据库 schema 高于此程序版本".into(),
        AliasError::LockTimeout => "获取锁超时".into(),
        AliasError::PermissionDenied => "权限不足".into(),
        AliasError::UnsafePath => "路径不安全".into(),
        AliasError::UnreliableFilesystem => "无法确认文件系统可靠性".into(),
        AliasError::Config(detail) => format!("配置错误: {detail}"),
        AliasError::ShellNotInstalled => "Shell 未安装".into(),
        AliasError::ShellNotReady(detail) => format!("Shell 集成未就绪: {detail}"),
        AliasError::SyntaxCheck(detail) => format!("生成文件语法检查失败: {detail}"),
        AliasError::PartialSync(detail) => format!("部分 Shell 同步失败: {detail}"),
        AliasError::Database(error) => format!("数据库错误: {error}"),
        AliasError::Serialization(error) => format!("序列化错误: {error}"),
        AliasError::Io(error) => format!("I/O 错误: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "aliasmgr-cli-i18n-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ))
    }

    fn write_config(root: &Path, language: Option<&str>) {
        use aliasmgr_core::config::{AppConfig, AppPaths};
        fs::create_dir_all(root).unwrap();
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let mut config = AppConfig::default();
        if let Some(language) = language {
            config.runtime.language = language.to_owned();
        }
        config.save(&paths).unwrap();
        if language.is_none() {
            let serialized = fs::read_to_string(paths.config_file()).unwrap();
            let legacy = serialized
                .lines()
                .filter(|line| !line.trim_start().starts_with("language ="))
                .collect::<Vec<_>>()
                .join("\n");
            fs::write(paths.config_file(), legacy).unwrap();
        }
    }

    fn args(values: &[&str]) -> Vec<OsString> {
        std::iter::once("aliasmgr")
            .chain(values.iter().copied())
            .map(OsString::from)
            .collect()
    }

    fn render(language: CliLanguage, argv: &[&str]) -> String {
        let mut command = localized_command(language);
        command
            .try_get_matches_from_mut(argv)
            .expect_err("help output is a clap error")
            .to_string()
    }

    #[test]
    fn language_parsing_is_strict_but_normalization_defaults_to_english() {
        assert_eq!(parse_language("en"), Some(CliLanguage::En));
        assert_eq!(parse_language(" zh "), Some(CliLanguage::Zh));
        assert_eq!(parse_language("fr"), None);
        assert_eq!(parse_language("EN"), None);
        assert_eq!(normalize_language("fr"), CliLanguage::En);
        assert_eq!(normalize_language(""), CliLanguage::En);
        assert_eq!(normalize_language("zh"), CliLanguage::Zh);
    }

    #[test]
    fn raw_argument_scan_uses_the_last_config_dir_and_both_spellings() {
        let zh = temp_root("scan-zh");
        let en = temp_root("scan-en");
        write_config(&zh, Some("zh"));
        write_config(&en, Some("en"));

        let zh_path = zh.to_string_lossy().into_owned();
        let en_path = en.to_string_lossy().into_owned();

        assert_eq!(
            detect_language_from_args(&args(&["--config-dir", &zh_path, "language"])),
            CliLanguage::Zh
        );
        assert_eq!(
            detect_language_from_args(&args(&["--config-dir", &zh_path, "language", "--help"])),
            CliLanguage::Zh
        );
        // Last occurrence wins regardless of position.
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &zh_path,
                "language",
                "--config-dir",
                &en_path,
            ])),
            CliLanguage::En
        );
        assert_eq!(
            detect_language_from_args(&args(
                &["--config-dir", &en_path, "--config-dir", &zh_path,]
            )),
            CliLanguage::Zh
        );
        // `--config-dir=<PATH>` and paths containing spaces.
        assert_eq!(
            detect_language_from_args(&args(&[&format!("--config-dir={zh_path}"), "language"])),
            CliLanguage::Zh
        );
        let spaced = temp_root("scan-spaced dir");
        write_config(&spaced, Some("zh"));
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &spaced.to_string_lossy(),
                "language",
            ])),
            CliLanguage::Zh
        );

        let _ = fs::remove_dir_all(zh);
        let _ = fs::remove_dir_all(en);
        let _ = fs::remove_dir_all(spaced);
    }

    #[test]
    fn detection_falls_back_to_english_for_missing_legacy_or_broken_configs() {
        let missing = temp_root("missing");
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &missing.to_string_lossy(),
                "language",
            ])),
            CliLanguage::En
        );

        let legacy = temp_root("legacy");
        write_config(&legacy, None);
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &legacy.to_string_lossy(),
                "language",
            ])),
            CliLanguage::En
        );

        let invalid = temp_root("invalid-language");
        write_config(&invalid, Some("fr"));
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &invalid.to_string_lossy(),
                "language",
            ])),
            CliLanguage::En
        );

        let broken = temp_root("broken-toml");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("config.toml"), "not = [valid").unwrap();
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &broken.to_string_lossy(),
                "--help",
            ])),
            CliLanguage::En
        );

        let not_utf8 = temp_root("not-a-dir");
        fs::write(&not_utf8, "file").unwrap();
        assert_eq!(
            detect_language_from_args(&args(&[
                "--config-dir",
                &not_utf8.to_string_lossy(),
                "language",
            ])),
            CliLanguage::En
        );

        for root in [missing, legacy, invalid, broken, not_utf8] {
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn chinese_help_lists_every_possible_value_for_enum_arguments() {
        fn walk(command: &Command, path: &str) {
            for arg in command.get_arguments() {
                let id = arg.get_id().as_str();
                if id == "help" || id == "version" {
                    continue;
                }
                let takes_values = arg
                    .get_num_args()
                    .map(|range| range.takes_values())
                    .unwrap_or(false);
                if !takes_values {
                    continue;
                }
                let names = arg
                    .get_possible_values()
                    .iter()
                    .map(|value| value.get_name().to_owned())
                    .collect::<Vec<_>>();
                let defaults = arg
                    .get_default_values()
                    .iter()
                    .map(|value| value.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                if names.is_empty() && defaults.is_empty() {
                    continue;
                }
                let (help, _) = zh_arg(path, id)
                    .unwrap_or_else(|| panic!("missing Chinese help for `{path} {id}`"));
                for name in names {
                    assert!(
                        help.contains(&name),
                        "`{path} {id}` localized help omits possible value `{name}`: {help}"
                    );
                }
                for default in defaults {
                    assert!(
                        help.contains(&default),
                        "`{path} {id}` localized help omits default `{default}`: {help}"
                    );
                }
            }
            for sub in command.get_subcommands() {
                walk(sub, &format!("{path} {}", sub.get_name()));
            }
        }
        walk(&localized_command(CliLanguage::Zh), "aliasmgr");
    }

    #[test]
    fn chinese_help_covers_every_command_and_argument() {
        let command = localized_command(CliLanguage::Zh);
        let root_about = command_zh("aliasmgr").expect("root text");
        assert!(root_about.about.contains("跨平台"));
        assert!(!root_about.long_about.is_empty());
        assert!(root_about.after_help.is_some());

        for arg in command.get_arguments() {
            let id = arg.get_id().as_str();
            if id == "help" || id == "version" {
                continue;
            }
            let (help, _) = zh_arg("aliasmgr", id)
                .unwrap_or_else(|| panic!("missing Chinese help for `aliasmgr {id}`"));
            assert!(
                !help.is_ascii(),
                "`aliasmgr {id}` help was not translated: {help}"
            );
        }

        fn walk(command: &Command, path: &str) {
            for sub in command.get_subcommands() {
                let name = sub.get_name();
                let sub_path = format!("{path} {name}");
                let text = command_zh(&sub_path)
                    .unwrap_or_else(|| panic!("missing Chinese text for `{sub_path}`"));
                assert!(
                    !text.about.is_ascii(),
                    "`{sub_path}` about was not translated: {}",
                    text.about
                );
                assert!(
                    !text.long_about.is_ascii(),
                    "`{sub_path}` long_about was not translated: {}",
                    text.long_about
                );
                for arg in sub.get_arguments() {
                    let id = arg.get_id().as_str();
                    if id == "help" || id == "version" {
                        continue;
                    }
                    let (help, _) = zh_arg(&sub_path, id)
                        .unwrap_or_else(|| panic!("missing Chinese help for `{sub_path} {id}`"));
                    assert!(
                        !help.is_ascii(),
                        "`{sub_path} {id}` help was not translated: {help}"
                    );
                }
                walk(sub, &sub_path);
            }
        }
        walk(&command, "aliasmgr");
    }

    #[test]
    fn chinese_help_keeps_command_and_argument_ids_and_parsers_stable() {
        type ArgShape = (String, bool, bool, Vec<String>, Vec<String>);
        type CommandShape = (String, Vec<ArgShape>);
        fn shape(command: &Command) -> Vec<CommandShape> {
            command
                .get_subcommands()
                .map(|sub| {
                    let args = sub
                        .get_arguments()
                        .map(|arg| {
                            (
                                arg.get_id().as_str().to_owned(),
                                arg.is_positional(),
                                arg.get_num_args()
                                    .map(|range| range.takes_values())
                                    .unwrap_or(false),
                                arg.get_possible_values()
                                    .iter()
                                    .map(|value| value.get_name().to_owned())
                                    .collect(),
                                arg.get_default_values()
                                    .iter()
                                    .map(|value| value.to_string_lossy().into_owned())
                                    .collect(),
                            )
                        })
                        .collect();
                    (sub.get_name().to_owned(), args)
                })
                .collect()
        }

        let english = localized_command(CliLanguage::En);
        let chinese = localized_command(CliLanguage::Zh);
        assert_eq!(shape(&english), shape(&chinese));
        assert_eq!(
            english.get_arguments().count(),
            chinese.get_arguments().count()
        );
        let chinese = chinese;
        chinese.debug_assert();
    }

    #[test]
    fn english_and_chinese_help_render_key_commands() {
        let english = render(CliLanguage::En, &["aliasmgr", "--help"]);
        for expected in [
            "Alias Manager stores command aliases",
            "Usage:",
            "Commands:",
            "add",
            "language",
            "EXAMPLES",
        ] {
            assert!(
                english.contains(expected),
                "missing {expected} in:\n{english}"
            );
        }
        assert!(!english.contains("用法:"));

        let chinese = render(CliLanguage::Zh, &["aliasmgr", "--help"]);
        for expected in [
            "Alias Manager 将命令别名保存在",
            "用法:",
            "命令:",
            "选项:",
            "language",
            "示例",
            "显示或设置共享的界面语言",
        ] {
            assert!(
                chinese.contains(expected),
                "missing {expected} in:\n{chinese}"
            );
        }
        for leaked in ["Commands:", "Options:", "Usage:", "EXAMPLES"] {
            assert!(
                !chinese.contains(leaked),
                "English help leaked `{leaked}`:\n{chinese}"
            );
        }
    }

    #[test]
    fn chinese_help_renders_every_subcommand_and_key_examples() {
        let command = localized_command(CliLanguage::Zh);
        let names = command
            .get_subcommands()
            .map(|sub| sub.get_name().to_owned())
            .collect::<Vec<_>>();
        for name in &names {
            if name == "help" {
                continue;
            }
            let output = render(CliLanguage::Zh, &["aliasmgr", name, "--help"]);
            assert!(output.contains("用法:"), "{name}:\n{output}");
            assert!(!output.contains("Possible values"), "{name}:\n{output}");
            assert!(!output.contains("[default:"), "{name}:\n{output}");
        }
        let short = render(CliLanguage::Zh, &["aliasmgr", "-h"]);
        assert!(short.contains("跨平台命令别名管理器"), "{short}");

        for argv in [
            vec!["aliasmgr", "add", "-h"],
            vec!["aliasmgr", "add", "--help"],
            vec!["aliasmgr", "help", "add"],
        ] {
            let output = render(CliLanguage::Zh, &argv);
            for expected in [
                "--exec",
                "--restrict-path",
                "示例",
                "aliasmgr add gs --exec git",
            ] {
                assert!(
                    output.contains(expected),
                    "missing {expected} in:\n{output}"
                );
            }
        }
        assert!(render(CliLanguage::Zh, &["aliasmgr", "add", "-h"]).contains("创建新别名"));
        assert!(
            render(CliLanguage::Zh, &["aliasmgr", "add", "--help"]).contains("创建新的别名记录")
        );

        for argv in [
            vec!["aliasmgr", "help", "language"],
            vec!["aliasmgr", "language", "-h"],
            vec!["aliasmgr", "language", "--help"],
        ] {
            let output = render(CliLanguage::Zh, &argv);
            for expected in [
                "要设置的语言。可选值: en（English）、zh（中文）",
                "用法:",
                "示例",
                "aliasmgr language zh",
            ] {
                assert!(
                    output.contains(expected),
                    "missing {expected} in:\n{output}"
                );
            }
        }
        assert!(render(CliLanguage::Zh, &["aliasmgr", "language", "-h"])
            .contains("显示或设置共享的界面语言"));
        assert!(
            render(CliLanguage::Zh, &["aliasmgr", "help", "language"]).contains("不带参数时打印")
        );

        let shell_install = render(CliLanguage::Zh, &["aliasmgr", "shell", "install", "--help"]);
        for expected in ["loader 块", "<Shell>", "退出码 12", "示例"] {
            assert!(
                shell_install.contains(expected),
                "missing {expected} in:\n{shell_install}"
            );
        }
    }

    #[test]
    fn chinese_help_renders_localized_possible_values_descriptions_and_defaults() {
        let root = render(CliLanguage::Zh, &["aliasmgr", "--help"]);
        for expected in [
            "table（人类可读表格）",
            "json（机器可读 JSON）",
            "默认: table",
            "<命令>",
        ] {
            assert!(root.contains(expected), "missing {expected} in:\n{root}");
        }
        for leaked in ["Possible values", "[default: table]"] {
            assert!(!root.contains(leaked), "English leaked `{leaked}`:\n{root}");
        }

        let add = render(CliLanguage::Zh, &["aliasmgr", "add", "--help"]);
        for expected in [
            "whitelist（仅允许在列出的目录内执行）",
            "blacklist（拒绝在列出的目录内执行）",
            "native_executable（直接运行可执行文件，默认）",
            "python_script（分类为 Python；仍直接运行可执行文件）",
            "powershell_script（分类为 PowerShell；仍直接运行可执行文件）",
            "batch（运行 .bat/.cmd 目标，并增加元字符检查）",
            "shell_script（分类为 Shell 脚本；仍直接运行可执行文件）",
            "java_jar（分类为 Java JAR；仍直接运行可执行文件）",
            "cmdlet（分类为 PowerShell cmdlet；仍直接运行可执行文件）",
            "change_directory（切换调用目录而不是运行工具）",
            "absolute（将可执行文件视为绝对路径或 PATH 查找，默认）",
            "relative_to_working_directory（相对于工作目录解释可执行文件）",
            "<名称>",
        ] {
            assert!(add.contains(expected), "missing {expected} in:\n{add}");
        }
        assert!(!add.contains("Possible values"), "{add}");
        assert!(!add.contains("[default:"), "{add}");

        let update = render(CliLanguage::Zh, &["aliasmgr", "update", "--help"]);
        for expected in [
            "whitelist（仅允许在列出的目录内执行）",
            "blacklist（拒绝在列出的目录内执行）",
            "native_executable（直接运行可执行文件，默认）",
            "python_script（分类为 Python；仍直接运行可执行文件）",
            "powershell_script（分类为 PowerShell；仍直接运行可执行文件）",
            "batch（运行 .bat/.cmd 目标，并增加元字符检查）",
            "shell_script（分类为 Shell 脚本；仍直接运行可执行文件）",
            "java_jar（分类为 Java JAR；仍直接运行可执行文件）",
            "cmdlet（分类为 PowerShell cmdlet；仍直接运行可执行文件）",
            "change_directory（切换调用目录而不是运行工具）",
            "absolute（将可执行文件视为绝对路径或 PATH 查找）",
            "relative_to_working_directory（相对于工作目录解释可执行文件）",
            "<名称>",
        ] {
            assert!(
                update.contains(expected),
                "missing {expected} in:\n{update}"
            );
        }
        assert!(!update.contains("Possible values"), "{update}");

        // Short `-h` carries the same localized value/default lines as `--help`.
        let update_short = render(CliLanguage::Zh, &["aliasmgr", "update", "-h"]);
        for expected in [
            "blacklist（拒绝在列出的目录内执行）",
            "change_directory（切换调用目录而不是运行工具）",
            "relative_to_working_directory（相对于工作目录解释可执行文件）",
        ] {
            assert!(
                update_short.contains(expected),
                "missing {expected} in:\n{update_short}"
            );
        }
        assert!(!update_short.contains("Possible values"), "{update_short}");
        assert!(!update_short.contains("[default:"), "{update_short}");

        let doctor = render(CliLanguage::Zh, &["aliasmgr", "doctor", "--help"]);
        for expected in ["table（文本报告）", "json（机器可读 JSON）"] {
            assert!(
                doctor.contains(expected),
                "missing {expected} in:\n{doctor}"
            );
        }
        assert!(!doctor.contains("Possible values"), "{doctor}");

        let language = render(CliLanguage::Zh, &["aliasmgr", "language", "--help"]);
        for expected in ["en（English）", "zh（中文）", "[语言]"] {
            assert!(
                language.contains(expected),
                "missing {expected} in:\n{language}"
            );
        }
        assert!(!language.contains("Possible values"), "{language}");
    }

    #[test]
    fn chinese_usage_placeholders_and_help_topics_are_localized() {
        let root = render(CliLanguage::Zh, &["aliasmgr", "--help"]);
        assert!(root.contains("用法: aliasmgr [OPTIONS] <命令>"), "{root}");

        let shell = render(CliLanguage::Zh, &["aliasmgr", "shell", "--help"]);
        assert!(shell.contains("用法: aliasmgr shell <命令>"), "{shell}");

        let help_help = render(CliLanguage::Zh, &["aliasmgr", "help", "help"]);
        assert!(
            help_help.contains("用法: aliasmgr help [命令]"),
            "help help usage was not localized:\n{help_help}"
        );
        assert!(help_help.contains("命令:"), "{help_help}");

        let nested_help = render(CliLanguage::Zh, &["aliasmgr", "help", "shell", "help"]);
        assert!(
            nested_help.contains("用法: aliasmgr shell help [命令]"),
            "nested help usage was not localized:\n{nested_help}"
        );
        let shell_help_help = render(CliLanguage::Zh, &["aliasmgr", "shell", "help", "help"]);
        assert!(
            shell_help_help.contains("用法: aliasmgr shell help [命令]"),
            "mirrored nested help usage was not localized:\n{shell_help_help}"
        );

        let english_help_help = render(CliLanguage::En, &["aliasmgr", "help", "help"]);
        assert!(
            english_help_help.contains("help [COMMAND]"),
            "{english_help_help}"
        );
    }

    #[test]
    fn messages_and_errors_follow_the_selected_pack() {
        assert_eq!(msg(CliLanguage::En, Msg::AliasAdded), "Alias added.");
        assert_eq!(msg(CliLanguage::Zh, Msg::AliasAdded), "别名已添加。");
        assert!(msg(CliLanguage::En, Msg::ReloadRequired).contains("reload"));
        assert!(msg(CliLanguage::Zh, Msg::ReloadRequired).contains("reload"));

        assert_eq!(
            synced_shell_results(CliLanguage::En, 2),
            "synced 2 shell results"
        );
        assert_eq!(
            synced_shell_results(CliLanguage::Zh, 2),
            "已同步 2 个 Shell 结果"
        );
        assert_eq!(
            shell_enabled(CliLanguage::En, "bash", true),
            "Enabled bash integration"
        );
        assert_eq!(
            shell_enabled(CliLanguage::Zh, "bash", true),
            "已启用 bash 集成"
        );
        assert_eq!(
            shell_loader_installed(CliLanguage::En, "zsh", false),
            "zsh loader is already installed"
        );
        assert_eq!(
            import_summary(CliLanguage::Zh, 1, 2, 3, 4),
            "已导入=1 已跳过=2 不支持=3 警告=4"
        );
        assert_eq!(
            language_current(CliLanguage::En, "en"),
            "Current language: en (English)"
        );
        assert_eq!(
            language_set(CliLanguage::Zh, "zh"),
            "语言已设置为 zh（中文）。"
        );

        let not_found = AliasError::NotFound("gs".into());
        assert_eq!(
            error_message(CliLanguage::En, &not_found),
            "alias not found: gs"
        );
        assert_eq!(error_message(CliLanguage::Zh, &not_found), "别名不存在: gs");
        let confidence = AliasError::ConfirmationRequired;
        assert_eq!(
            error_message(CliLanguage::En, &confidence),
            confidence.to_string()
        );
        assert!(error_message(CliLanguage::Zh, &confidence).contains("需要确认"));

        assert!(tui_not_compiled(CliLanguage::En).contains("TUI support is not compiled in"));
        assert!(tui_not_compiled(CliLanguage::Zh).contains("未编译 TUI 支持"));
    }

    #[test]
    fn english_doctor_output_has_no_chinese_for_new_finding_codes() {
        use aliasmgr_core::doctor::DoctorFinding;
        use aliasmgr_core::model::ShellKind;
        let cases = [
            (
                "executable_override_missing",
                "Shell Bash 可执行文件覆盖路径不存在",
                "修正或清除 shells.executables 覆盖",
            ),
            (
                "executable_override_not_executable",
                "Shell Bash 可执行文件覆盖路径不可执行",
                "修正文件权限或清除 shells.executables 覆盖",
            ),
            (
                "legacy_loader_block",
                "旧配置位置仍有 Alias Manager 标记块",
                "运行 aliasmgr uninstall 清理旧位置的标记块",
            ),
        ];
        for (code, zh_message, zh_action) in cases {
            let finding = DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code,
                message: zh_message.to_string(),
                action: Some(zh_action.to_string()),
                detail: None,
            };
            let message = doctor_finding_message(CliLanguage::En, &finding);
            let action = doctor_finding_action(CliLanguage::En, &finding).unwrap();
            assert!(
                message.is_ascii(),
                "{code}: English doctor message leaked non-ASCII: {message}"
            );
            assert!(
                action.is_ascii(),
                "{code}: English doctor action leaked non-ASCII: {action}"
            );
            assert!(message.contains("Bash"), "{code}: {message}");
            assert!(!message.is_empty() && !action.is_empty());
            // Chinese mode keeps the core wording verbatim.
            assert_eq!(
                doctor_finding_message(CliLanguage::Zh, &finding),
                zh_message
            );
            assert_eq!(
                doctor_finding_action(CliLanguage::Zh, &finding).as_deref(),
                Some(zh_action)
            );
        }
    }
}
