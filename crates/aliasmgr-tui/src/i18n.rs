//! Central TUI language packs (English and Chinese) and formatting helpers.
//!
//! `runtime.language` in the shared `config.toml` is the single persisted
//! language mode (default `en`); the TUI reads it at startup and when the
//! shared configuration is reloaded. Every user-visible TUI string goes
//! through this table so both packs stay complete and reviewable.

use aliasmgr_core::{
    config::normalize_language,
    doctor::{DoctorFinding, STALE_ACTION_MANUAL, STALE_ACTION_SYNC},
    shell_setup::ShellReadinessProblem,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Zh,
}

impl Language {
    pub fn from_config_value(value: &str) -> Self {
        match normalize_language(value) {
            "zh" => Self::Zh,
            _ => Self::En,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Zh => "zh",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Zh => "中文",
        }
    }

    pub const fn other(self) -> Self {
        match self {
            Self::En => Self::Zh,
            Self::Zh => Self::En,
        }
    }

    pub fn text(self, key: Key) -> &'static str {
        key.text(self)
    }
}

macro_rules! text_keys {
    ($( $name:ident => ($en:literal, $zh:literal) ),* $(,)?) => {
        /// One stable translation key. Both language packs are matched
        /// exhaustively below so a key cannot be missing a translation.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(clippy::enum_variant_names)]
        pub enum Key {
            $($name),*
        }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$name),*];

            pub fn text(self, language: Language) -> &'static str {
                match language {
                    Language::En => match self {
                        $(Key::$name => $en),*
                    },
                    Language::Zh => match self {
                        $(Key::$name => $zh),*
                    },
                }
            }
        }
    };
}

text_keys! {
    // ── Shared / header / status markers ─────────────────────────────
    AppName => ("Alias Manager", "Alias Manager"),
    RootLabel => ("root: ", "根目录："),
    Ready => ("Ready. Press ? for help.", "就绪。按 ? 查看帮助。"),
    RevLabel => ("rev {}", "修订 {}"),
    FocusPrefix => ("focus: {}", "焦点：{}"),
    FocusModal => ("modal", "弹窗"),
    FocusList => ("list", "列表"),
    FocusDetail => ("detail", "详情"),
    FocusField => ("field {}", "字段 {}"),
    FocusPreview => ("preview", "预览"),
    FocusDoctor => ("doctor", "诊断"),
    FocusHelp => ("help", "帮助"),
    FocusSyncReport => ("sync report", "同步报告"),
    FocusBulkResult => ("bulk results", "批量结果"),
    FocusImport => ("import", "导入"),
    FocusExport => ("export", "导出"),
    FocusSettingsField => ("settings field {}", "设置字段 {}"),
    FocusShellIntegration => ("shell integration", "Shell 集成"),
    FocusUninstall => ("uninstall", "卸载"),
    FocusTag => (" [focus]", " [焦点]"),
    ScreenAliasDetail => ("Alias detail", "别名详情"),
    ScreenAliases => ("Aliases", "别名"),
    ScreenEditAlias => ("Edit alias", "编辑别名"),
    ScreenPreview => ("Preview", "预览"),
    ScreenDoctor => ("Doctor", "诊断"),
    ScreenHelp => ("Help", "帮助"),
    ScreenSyncResults => ("Sync results", "同步结果"),
    ScreenBulkResults => ("Bulk results", "批量结果"),
    ScreenImport => ("Import", "导入"),
    ScreenExport => ("Export", "导出"),
    ScreenSettings => ("Settings", "设置"),
    ScreenShellIntegration => ("Shell integration", "Shell 集成"),
    ScreenUninstall => ("Uninstall", "卸载"),
    TooSmallHeading => ("Terminal too small", "终端窗口过小"),
    TooSmallDetail => ("{}x{}; the TUI needs at least {}x{}.", "{}x{}；TUI 至少需要 {}x{}。"),
    TooSmallExit => ("Resize the terminal, or press q / Ctrl+C to exit.", "请调整终端大小，或按 q / Ctrl+C 退出。"),
    RefreshedAgo => ("refreshed {}s ago", "{} 秒前刷新"),
    BusyPrefix => ("busy: {}", "忙碌：{}"),
    ExternalChangeSeen => ("external change seen", "检测到外部变更"),
    SearchHighlight => ("search: ", "搜索："),
    SyncNeeded => ("sync: needed", "同步：需要"),
    SyncUpToDate => ("sync: up to date", "同步：已是最新"),
    ModeAliasDefinition => ("alias definition", "别名定义"),
    ModeWholeShellFile => ("whole shell file", "整个 Shell 文件"),
    EmptyString => ("(empty string)", "（空字符串）"),
    EmptyEntry => ("(empty)", "（空）"),
    EmptyKey => ("(empty key)", "（空键）"),
    NoneValue => ("(none)", "（无）"),
    NoneEntry => ("    (none)", "    （无）"),
    NotChecked => ("[not checked]", "[未检查]"),
    Yes => ("yes", "是"),
    No => ("no", "否"),
    RecordFallback => ("record", "记录"),
    ConfigToml => ("config.toml", "config.toml"),

    // ── Browse list / empty states ───────────────────────────────────
    ListTitle => ("Aliases ({}) {}{}", "别名（{}） {}{}"),
    ListShellsPrefix => ("sh:", "壳:"),
    ListTagsPrefix => ("tg:", "标:"),
    EmptyNoAliases => ("No aliases yet.", "还没有别名。"),
    EmptyNoAliasesHint => ("Press n to create one. The database is shared with the CLI and GUI.", "按 n 新建别名。数据库与 CLI 和 GUI 共享。"),
    EmptyNoMatches => ("No aliases match this filter.", "没有符合当前筛选条件的别名。"),
    EmptyNoMatchesHint => ("Press / and Esc to clear it.", "按 / 后再按 Esc 清除筛选。"),
    NoAliasSelected => ("No alias selected.", "未选择别名。"),
    NoAliasSelectedStatus => ("no alias selected", "未选择别名"),
    DetailTitleEnter => ("Detail  (Enter/Tab){}", "详情（Enter/Tab）{}"),
    DetailTitleBack => ("Detail  (Esc back){}", "详情（Esc 返回）{}"),

    // ── Detail pane ──────────────────────────────────────────────────
    DBRevision => ("  DB revision {}", "  DB 修订 {}"),
    DescriptionLabel => ("Description: ", "描述："),
    TargetTypeLabel => ("Target type: ", "目标类型："),
    ExecutableLabel => ("Executable: ", "可执行文件："),
    FixedArgsLabel => ("Fixed args: ", "固定参数："),
    FixedArgsFieldLabel => ("Fixed args ({}):", "固定参数（{}）："),
    FixedArgsSummary => ("{} (one argv element per row)", "{}（每行一个 argv 元素）"),
    PassUserArgsLabel => ("Pass user args: ", "传递用户参数："),
    ArgvPreviewHeading => ("argv preview", "argv 预览"),
    ArgvInsertHint => ("  {{args}} inserts user arguments at that position; nothing is split or evaluated.", "  {{args}} 会在该位置插入用户参数；不会拆分或求值。"),
    ArgvUnavailable => ("! argv unavailable: {}", "! argv 不可用：{}"),
    ShellsLabel => ("Shells: ", "Shell："),
    TagsLabel => ("Tags: ", "标签："),
    WorkingDirLabel => ("Working dir: ", "工作目录："),
    PathModeLabel => ("Path mode: ", "路径模式："),
    RestrictionLabel => ("Restriction: ", "限制："),
    RestrictionValue => ("{}: {}", "{}：{}"),
    StatusLayersHeading => ("Status layers", "状态层"),
    ReloadLabel => ("Reload [{}]: ", "重载 [{}]："),
    UpdatedLabel => ("Updated: {}", "更新时间：{}"),
    EnvironmentDetail => ("Environment: {} key(s), sensitive values masked", "环境变量：{} 项，敏感值已隐藏"),
    SavingNote => ("Saving writes the database only. Press s to sync; reload is never automatic.", "保存只会写入数据库。按 s 同步；重载永远不会自动执行。"),
    SavingNoteAuto => ("Saving writes the database and auto-syncs affected shells when enabled. Reload is never automatic.", "保存会写入数据库，并在启用自动同步时自动同步受影响的 Shell。重载永远不会自动执行。"),
    PathModeAbsolute => ("absolute", "绝对路径"),
    PathModeRelative => ("relative_to_working_directory", "相对于工作目录"),
    RestrictionNone => ("none", "无"),
    RestrictionWhitelist => ("whitelist", "白名单"),
    RestrictionBlacklist => ("blacklist", "黑名单"),

    // ── Target types and model labels ────────────────────────────────
    TargetTypeNativeExecutable => ("native_executable", "本机可执行文件"),
    TargetTypePythonScript => ("python_script", "Python 脚本"),
    TargetTypePowerShellScript => ("powershell_script", "PowerShell 脚本"),
    TargetTypeBatch => ("batch", "批处理"),
    TargetTypeShellScript => ("shell_script", "Shell 脚本"),
    TargetTypeJavaJar => ("java_jar", "Java JAR"),
    TargetTypeCmdlet => ("cmdlet", "Cmdlet"),
    TargetTypeChangeDirectory => ("change_directory", "切换目录"),
    TargetTypeRawShellCommand => ("raw_shell_command", "原始 Shell 命令"),
    SemanticsNativeExecutable => ("runs `executable` directly", "直接运行 `executable`"),
    SemanticsPythonScript => ("classification only; runs `executable` directly (use executable=python, args=script.py)", "仅作分类；直接运行 `executable`（使用 executable=python, args=script.py）"),
    SemanticsPowerShellScript => ("classification only; runs `executable` directly (no interpreter is added)", "仅作分类；直接运行 `executable`（不会添加解释器）"),
    SemanticsBatch => ("runs through the batch executor; % ! & | ^ < > are rejected", "通过批处理执行器运行；会拒绝 % ! & | ^ < >"),
    SemanticsShellScript => ("classification only; runs `executable` directly (no interpreter is added)", "仅作分类；直接运行 `executable`（不会添加解释器）"),
    SemanticsJavaJar => ("classification only; runs `executable` directly (use executable=java, args=-jar ...)", "仅作分类；直接运行 `executable`（使用 executable=java, args=-jar ...）"),
    SemanticsCmdlet => ("classification only; runs `executable` directly", "仅作分类；直接运行 `executable`"),
    SemanticsChangeDirectory => ("changes the invocation directory instead of running a tool", "切换调用目录而不是运行工具"),
    SemanticsRawShellCommand => ("unsupported: raw shell commands are rejected by the model", "不支持：模型会拒绝原始 Shell 命令"),
    ShellChoiceEnabled => ("[enabled]", "[已启用]"),
    ShellChoiceDisabled => ("[disabled]", "[已禁用]"),
    ShellChoiceNotInstalled => ("[not installed]", "[未安装]"),
    ShellChoiceLoaderInvalid => ("[loader invalid]", "[加载器无效]"),
    ShellChoiceWsl => ("[wsl: integrate inside WSL]", "[wsl：请在 WSL 内集成]"),
    FieldName => ("Name", "名称"),
    FieldTargetType => ("Target type", "目标类型"),
    FieldExecutable => ("Executable", "可执行文件"),
    FieldFixedArgs => ("Fixed args", "固定参数"),
    FieldPassArgs => ("Pass user args", "传递用户参数"),
    FieldShells => ("Shells", "Shell"),
    FieldDescription => ("Description", "描述"),
    FieldTags => ("Tags", "标签"),
    FieldWorkingDir => ("Working dir", "工作目录"),
    FieldEnvironment => ("Environment", "环境变量"),
    FieldPathMode => ("Path mode", "路径模式"),
    FieldRestriction => ("Restriction", "限制"),
    FieldRestrictionPaths => ("Restriction paths", "限制路径"),
    DraftEnvEmpty => ("environment key must not be empty", "环境变量键不能为空"),
    DraftEnvContainsEquals => ("environment key must not contain '='", "环境变量键不能包含 '='"),
    DraftChooseRestriction => ("choose whitelist or blacklist for the restriction paths", "请为限制路径选择白名单或黑名单"),
    DraftChecksum => ("could not build record checksum: {}", "无法生成记录校验和：{}"),

    // ── Editor ───────────────────────────────────────────────────────
    EditorTitleNew => ("New alias", "新建别名"),
    EditorTitleEdit => ("Edit {}", "编辑 {}"),
    EditorFocusTag => (" [field: {}]", " [字段：{}]"),
    DraftChecksTitle => ("Draft checks", "草稿检查"),
    TargetTypeChangeHint => ("{}  [left/right to change]", "{}  [左右键切换]"),
    ListEditHint => ("  a add  d delete  J/K reorder  Enter edit", "  a 添加  d 删除  J/K 调整顺序  Enter 编辑"),
    PassArgsToggleLine => ("{} Pass user args  [Space/Enter toggle]", "{} 传递用户参数  [Space/Enter 切换]"),
    ShellsFieldLabel => ("Shells:", "Shell："),
    ShellsToggleHint => ("  Space toggle", "  Space 切换"),
    TagsFieldLabel => ("Tags ({}):", "标签（{}）："),
    EnvironmentEditorLabel => ("Environment ({} keys, sensitive values masked):", "环境变量（{} 项，敏感值已隐藏）："),
    EnvironmentEditHint => ("  a add  d delete  Enter edit value", "  a 添加  d 删除  Enter 编辑值"),
    EditListPrefix => ("    edit: ", "    编辑："),
    EnvEditKeyHint => ("    edit key: ", "    编辑键："),
    EnvEditValueHint => ("    edit value (visible only while editing): ", "    编辑值（仅在编辑时可见）："),
    PathModeToggleHint => ("  [Space toggle]", "  [Space 切换]"),
    RestrictionChangeHint => ("  [left/right to change]", "  [左右键切换]"),
    RestrictionPathsLabel => ("Restriction paths ({}):", "限制路径（{}）："),
    F3Hide => ("F3 hide advanced fields", "F3 隐藏高级字段"),
    F3Show => ("F3 show advanced fields (working dir, env, path mode, restriction)", "F3 显示高级字段（工作目录、环境变量、路径模式、限制）"),
    ArgvPreviewHint => ("one element per line; | is not involved", "每行一个元素；不涉及 | 拼接"),
    TargetSemanticsHeading => ("target semantics", "目标类型语义"),
    CoreValidateOk => ("[ok] core validate_alias accepts this draft", "[ok] 核心 validate_alias 已接受此草稿"),
    ConflictRevision => ("! conflict: stored revision is now {}", "! 冲突：已存储修订现为 {}"),
    CtrlSWritesNote => ("Ctrl+S writes the database only.", "Ctrl+S 只写入数据库。"),
    SyncReloadNote => ("Sync and reload are separate, explicit steps.", "同步与重载是两个独立的显式步骤。"),
    CtrlSWritesNoteAuto => ("Ctrl+S saves; auto-sync when auto_sync is on.", "Ctrl+S 保存；启用 auto_sync 时自动同步。"),
    SyncReloadNoteAuto => ("Reload is never automatic.", "重载永远不会自动执行。"),
    NamesMore => (", +{} more", "，另有 {} 项"),
    SparkArgPlaceholder => ("<arg1>", "<arg1>"),
    SparkArgPlaceholder2 => ("<arg2>", "<arg2>"),

    // ── Import / export state and screens ────────────────────────────
    ImportTitleInput => ("Import aliases", "导入别名"),
    ImportTitlePreviewWorking => ("Import preview (working)", "导入预览（处理中）"),
    ImportTitlePreview => ("Import preview", "导入预览"),
    ImportTitleConfirming => ("Importing accepted records", "正在导入已接受的记录"),
    ImportTitleResult => ("Import result", "导入结果"),
    ExportTitleInput => ("Export aliases", "导出别名"),
    ExportTitleOverwrite => ("Export: overwrite?", "导出：是否覆盖？"),
    ExportTitleResult => ("Export result", "导出结果"),
    LabelFile => ("File: ", "文件："),
    LabelFormat => ("Format: ", "格式："),
    LabelConflictStrategy => ("Conflict strategy: ", "冲突策略："),
    LabelScope => ("Scope: ", "范围："),
    FormatExtension => ("{} (extension-based)", "{}（按扩展名判断）"),
    FormatHint => (".toml => TOML, anything else => JSON", ".toml => TOML，其他 => JSON"),
    StrategyAsk => ("Ask (conflicts are skipped after preview)", "询问（预览后跳过冲突）"),
    StrategySkip => ("Skip", "跳过"),
    StrategyOverwrite => ("Overwrite", "覆盖"),
    StrategyRename => ("Rename", "重命名"),
    StrategyHint => ("  (c changes)", "  （按 c 切换）"),
    ImportBusyHint => ("Reading and validating in the background; nothing is written during preview.", "正在后台读取并校验；预览期间不会写入任何内容。"),
    ImportPreviewOnlyHint => ("Preview only: the database has not been changed. y imports the accepted records atomically.", "仅预览：数据库尚未更改。按 y 以原子方式导入已接受的记录。"),
    ImportRefreshingHint => ("Refreshing the read-only preview...", "正在刷新只读预览..."),
    ImportConfirmingHint => ("Importing accepted records in one transaction...", "正在一个事务中导入已接受的记录..."),
    ImportCommittedHint => ("Import committed in one transaction. Esc returns to the alias list.", "已在一个事务中提交导入。按 Esc 返回别名列表。"),
    ImportInputHint => ("Enter previews imports/skips/warnings without writing. Esc cancels.", "按 Enter 预览导入/跳过/警告，不会写入。按 Esc 取消。"),
    ReportCounts => ("imported={} skipped={} unsupported={} warnings={}", "已导入={} 已跳过={} 不支持={} 警告={}"),
    LabelImported => ("Imported", "已导入"),
    LabelSkipped => ("Skipped", "已跳过"),
    LabelUnsupported => ("Unsupported", "不支持"),
    LabelWarnings => ("Warnings:", "警告："),
    ExportScopeAll => ("all aliases in the shared database ({} loaded)", "共享数据库中的全部别名（已加载 {} 条）"),
    ExportSensitiveHint => ("Sensitive environment variables are omitted by core; values are never shown.", "核心会省略敏感环境变量；值永远不会显示。"),
    ExportBusyHint => ("Exporting in the background...", "正在后台导出..."),
    ExportInputHint => ("Enter exports after confirmation if the file exists. Esc cancels.", "按 Enter 导出（若文件已存在会先确认）。按 Esc 取消。"),
    ExportOverwriteHint => ("The target file already exists. y overwrites it, n/Esc returns to the path.", "目标文件已存在。按 y 覆盖，按 n/Esc 返回路径输入。"),
    ExportResult => ("Exported {} alias(es) as {} to {}.", "已导出 {} 个别名（格式 {}）到 {}。"),
    EscReturnsHint => ("Esc returns to the alias list.", "按 Esc 返回别名列表。"),
    ImportEnterPathError => ("enter a file path to import", "请输入要导入的文件路径"),
    ExportEnterPathError => ("enter a file path to export", "请输入要导出的文件路径"),
    TargetIsDirectoryError => ("target is a directory: {}", "目标是目录：{}"),

    // ── Settings ─────────────────────────────────────────────────────
    SettingsTitle => ("Settings [field: {}]", "设置 [字段：{}]"),
    SettingsConfigDir => ("Config dir: ", "配置目录："),
    SettingsFixedAtStartup => ("  (fixed at startup)", "  （启动时固定）"),
    SettingsConfigRootHint => ("Change the config root only by restarting with ALIASMGR_CONFIG_DIR or --config-dir.", "只能在重启时通过 ALIASMGR_CONFIG_DIR 或 --config-dir 更改配置根。"),
    SettingsSharedHint => ("These settings are shared with the CLI and GUI; config.toml is the only file written.", "这些设置与 CLI 和 GUI 共享；只会写入 config.toml。"),
    SettingsEffectsHeading => ("Effects", "作用"),
    EffectBackups => ("  backups.rc_keep/generated_keep/db_keep and logs.keep_files apply to future rotations.", "  backups.rc_keep/generated_keep/db_keep 与 logs.keep_files 作用于后续轮转。"),
    EffectDefaultShell => ("  runtime.default_shell is saved to shared config but is not currently consumed by the CLI or this TUI.", "  runtime.default_shell 会保存到共享配置，但目前 CLI 与 TUI 不会使用它。"),
    EffectLanguage => ("  runtime.language is the shared language mode (default en, en/zh). L toggles it here; changing Settings persists it immediately for CLI, GUI and this TUI.", "  runtime.language 是共享语言模式（默认 en，支持 en/zh）。在此按 L 可切换；在设置中更改会立即持久化，供 CLI、GUI 和本 TUI 使用。"),
    EffectAllowRelative => ("  allow_relative_paths also governs alias working directories: when off, the TUI, CLI and GUI reject relative working directories.", "  allow_relative_paths 同时约束别名工作目录：关闭时，TUI、CLI 与 GUI 都会拒绝相对工作目录。"),
    EffectAutoSync => ("  runtime.auto_sync runs one background sync after each successful TUI write; s remains the manual retry.", "  runtime.auto_sync 会在每次成功的 TUI 写入后运行一次后台同步；s 仍可手动重试。"),
    EffectAutoSyncOff => ("  runtime.auto_sync is off: writes only touch the database; press s to sync (reload is never automatic).", "  runtime.auto_sync 已关闭：写入只会更新数据库；按 s 同步（重载永远不会自动执行）。"),
    EffectShellPanel => ("  Shell integration panel: enabled intent, detection, loader status/path, path overrides, preview + apply.", "  Shell 集成面板：启用意图、检测、加载器状态/路径、路径覆盖、预览与应用。"),
    SettingsFieldShellIntegration => ("shells.enabled (shell integration panel)", "shells.enabled（Shell 集成面板）"),
    SettingsDisplayNone => ("(none)", "（无）"),
    SettingsAllowed => ("[x] allowed", "[x] 允许"),
    SettingsDenied => ("[ ] denied", "[ ] 拒绝"),
    SettingsEnabledValue => ("[x] enabled", "[x] 已启用"),
    SettingsDisabledValue => ("[ ] disabled", "[ ] 已禁用"),
    SettingsShellPanelPrompt => ("press Enter to open the shell integration panel", "按 Enter 打开 Shell 集成面板"),
    SettingsMustBeNonNegative => ("{} must be a non-negative integer", "{} 必须是非负整数"),
    SettingsMustBeAtMost => ("{} must be <= {}", "{} 必须 <= {}"),
    SettingsReloadBeforeSaveFailed => ("could not reload config.toml before saving: {}; settings were not saved", "保存前无法重新读取 config.toml：{}；设置未保存"),
    SettingsPermissionDenied => ("permission denied writing {}; settings were not saved", "写入 {} 时权限被拒绝；设置未保存"),
    SettingsDirMissing => ("configuration directory is missing for {}; settings were not saved", "{} 的配置目录缺失；设置未保存"),
    SettingsSaveFailed => ("could not save {}: {}; settings were not saved", "无法保存 {}：{}；设置未保存"),
    SettingsSaved => ("settings saved to the shared config.toml; CLI/GUI see the same values (restart the shell after changing the default shell)", "设置已保存到共享 config.toml；CLI/GUI 将看到相同的值（更改默认 Shell 后请重启 Shell）"),
    SettingsShellPanelDirty => ("save or discard settings first; the shell panel keeps the shared config consistent", "请先保存或放弃设置；Shell 面板需要共享配置保持一致"),
    SettingsLoadFailed => ("could not load config.toml: {}", "无法加载 config.toml：{}"),

    // ── Preview / Doctor / Sync report ───────────────────────────────
    PreviewUnavailable => ("! preview unavailable: {}", "! 预览不可用：{}"),
    RowsZero => ("rows 0/0", "行 0/0"),
    RowsRange => ("rows {}-{}/{}", "行 {}-{}/{}"),
    PreviewTitle => ("Preview [{}] {}  {}  {}  (sensitive env masked)", "预览 [{}] {}  {}  {}  （敏感环境变量已隐藏）"),
    DoctorScanning => ("Scanning read-only diagnostics...", "正在扫描只读诊断..."),
    DoctorFailed => ("! doctor failed: {}", "! 诊断失败：{}"),
    DoctorNoFindings => ("No findings.", "没有发现问题。"),
    DoctorNoFindingsHint => ("Press r to rescan, s to sync, Esc to go back.", "按 r 重新扫描，按 s 同步，按 Esc 返回。"),
    DoctorActionPrefix => ("      action: {}", "      操作：{}"),
    DoctorDetailPrefix => ("      detail: {}", "      详情：{}"),
    DoctorTitle => ("Doctor ({} findings) sel {}  {}", "诊断（{} 个问题） 选中 {}  {}"),
    SyncTitleRevision => ("{} (revision {})", "{}（修订 {}）"),
    SyncAutoTitle => ("Auto-sync results after {}", "自动同步结果（来自{}）"),
    SyncRetryTitle => ("Sync retry results", "同步重试结果"),
    SyncResultsTitle => ("Sync results", "同步结果"),
    SyncStatusOk => ("Ok", "成功"),
    SyncStatusFailed => ("Failed", "失败"),
    SyncStatusStale => ("Stale", "已过期"),
    SyncStatusLoaderMissing => ("LoaderMissing", "缺少加载器"),
    SyncStatusUnknown => ("Unknown", "未知"),
    SyncGeneratedLabel => ("  generated: ", "  生成文件："),
    SyncLoaderLabel => ("  loader: ", "  加载器："),
    SyncLoaderInstalled => ("installed", "已安装"),
    SyncLoaderNotInstalled => ("not installed", "未安装"),
    SyncLoaderCode => (" ({})", "（{}）"),
    SyncReloadLabel => ("  reload: ", "  重载："),
    ReloadNotExecuted => ("Reload is NOT executed automatically. Run the command above in this terminal.", "重载不会自动执行。请在此终端中运行上面的命令。"),
    ReasonSave => ("save", "保存"),
    ReasonDelete => ("delete", "删除"),
    ReasonRename => ("rename", "重命名"),
    ReasonEnable => ("enable", "启用"),
    ReasonDisable => ("disable", "禁用"),
    ReasonImport => ("import", "导入"),

    // Doctor finding codes (localized by stable code; fall back to core text).
    DoctorDatabaseMissingMessage => ("The alias database file is missing from the configured directory.", "配置目录中缺少别名数据库文件。"),
    DoctorDatabaseMissingAction => ("Create the config directory or run any alias command to initialize the database.", "创建配置目录或运行任意别名命令以初始化数据库。"),
    DoctorGeneratedMissingMessage => ("The generated definition file for this shell is missing.", "此 Shell 的生成定义文件缺失。"),
    DoctorGeneratedUnreadableMessage => ("The generated definition file for this shell cannot be read as UTF-8.", "此 Shell 的生成定义文件无法按 UTF-8 读取。"),
    DoctorGeneratedModifiedMessage => ("The generated definition file was changed outside Alias Manager or is missing its checksum marker.", "生成的定义文件被 Alias Manager 之外的程序修改，或缺少校验和标记。"),
    DoctorSyncFailedMessage => ("The last sync for this shell failed.", "此 Shell 上次同步失败。"),
    DoctorExecutableOverrideMissingMessage => ("A shells.executables override points to a path that does not exist; this shell is treated as not detected.", "shells.executables 覆盖指向的路径不存在；此 Shell 视为未检测到。"),
    DoctorExecutableOverrideNotExecutableMessage => ("A shells.executables override points to a file that is not executable; this shell is treated as not detected.", "shells.executables 覆盖指向的文件不可执行；此 Shell 视为未检测到。"),
    DoctorLegacyLoaderBlockMessage => ("An Alias Manager marker block still exists in a profile path recorded before an override was cleared or changed.", "在清除或更改路径覆盖前记录过的 Profile 路径中仍存在 Alias Manager 标记块。"),
    DoctorLoaderMissingMessage => ("The Alias Manager loader is not installed in this shell profile.", "此 Shell 配置文件中未安装 Alias Manager 加载器。"),
    DoctorLoaderUnsupportedMessage => ("This shell is enabled but not installed on this platform, so no profile target is available for a loader.", "此 Shell 已启用但未在当前平台安装，没有可用的 profile 目标来安装加载器。"),
    DoctorLoaderUnsupportedAction => ("Install this shell on this platform, or disable it in Shell integration settings.", "在此平台安装该 Shell，或在 Shell 集成设置中禁用该 Shell。"),
    DoctorExecutableOverrideMissingAction => ("Fix or clear the shells.executables override in config.toml.", "修正或清除 config.toml 中的 shells.executables 覆盖。"),
    DoctorExecutableOverrideNotExecutableAction => ("Fix the file permissions or clear the shells.executables override in config.toml.", "修正文件权限或清除 config.toml 中的 shells.executables 覆盖。"),
    DoctorLegacyLoaderBlockAction => ("Run aliasmgr uninstall, or use GUI Settings > Danger zone > Uninstall, to remove the marker block at the old location.", "运行 aliasmgr uninstall（或 GUI 设置 → 危险区域 → 卸载）清理旧位置的标记块。"),
    DoctorLoaderMissingAction => ("Reinstall shell integration.", "重新安装 Shell 集成。"),
    DoctorStaleMessage => ("The generated definition file is behind the alias database.", "生成的定义文件落后于别名数据库。"),
    DoctorStaleActionSync => ("Run a sync for this shell.", "为此 Shell 执行同步。"),
    DoctorStaleActionManual => ("This shell has no aliases; remove its generated file manually or create an alias and sync again.", "此 Shell 已无别名；请手动删除对应生成文件，或创建别名后重新同步。"),
    DoctorUnreliableFilesystemMessage => ("The config directory is on a filesystem that may not persist changes reliably.", "配置目录所在文件系统可能无法可靠持久化更改。"),
    DoctorUnreliableFilesystemAction => ("Move the config directory to a local disk.", "将配置目录移到本地磁盘。"),
    DoctorRenderFailedMessage => ("The expected generated content for this shell could not be rendered.", "无法渲染此 Shell 的预期生成内容。"),
    DoctorLoaderUnreadableMessage => ("The Alias Manager loader block in this shell profile cannot be read.", "无法读取此 Shell 配置文件中的 Alias Manager 加载块。"),
    DoctorLoaderUnreadableAction => ("Check the profile permissions and unpaired markers, then retry.", "检查配置文件权限和不成对的标记后重试。"),
    DoctorLoaderPermissionMessage => ("The shell profile cannot be read or written because access was denied.", "访问被拒绝，无法读取或写入 Shell 配置文件。"),
    DoctorLoaderPermissionAction => ("Fix the profile file permissions, then retry.", "修复配置文件权限后重试。"),
    DoctorLoaderIoMessage => ("The shell profile could not be read because of a filesystem error.", "由于文件系统错误，无法读取 Shell 配置文件。"),
    DoctorLoaderIoAction => ("Check that the profile path is a readable file, then retry.", "检查配置文件路径是否为可读文件后重试。"),
    DoctorLoaderUnsafeMessage => ("The Alias Manager markers in this shell profile are missing, duplicated, or out of order.", "此 Shell 配置文件中的 Alias Manager 标记缺失、重复或顺序错误。"),
    DoctorLoaderUnsafeAction => ("Fix or remove the marked block by hand, then retry.", "手动修复或移除标记块后重试。"),
    DoctorConfigInvalidMessage => ("The configuration file cannot be parsed, so loader paths cannot be resolved.", "无法解析配置文件，因此无法解析加载器路径。"),
    DoctorConfigInvalidAction => ("Fix config.toml, then rescan.", "修复 config.toml 后重新扫描。"),
    DoctorLoaderSharedPathMessage => ("Multiple shells resolve to the same profile path, but one loader block can source only one generated file. Move one shell to its own profile.", "多个 Shell 解析到同一个配置文件路径，但一个加载块只能加载一个生成文件。请将一个 Shell 移到独立配置文件。"),
    DoctorLoaderSharedPathAction => ("Configure a distinct profile path for each shell.", "为每个 Shell 配置不同的配置文件路径。"),

    // ── Footer / key bar labels ──────────────────────────────────────
    KeyMove => ("move", "移动"),
    KeyDetail => ("detail", "详情"),
    KeySearch => ("search", "搜索"),
    KeyNew => ("new", "新建"),
    KeyEdit => ("edit", "编辑"),
    KeyRename => ("rename", "重命名"),
    KeyOnOff => ("on/off", "启停"),
    KeyDeleteDestructive => ("delete (!)", "删除 (!)"),
    KeyDelete => ("delete", "删除"),
    KeySync => ("sync", "同步"),
    KeySyncRetry => ("sync/retry", "同步/重试"),
    KeyPreview => ("preview", "预览"),
    KeyDoctor => ("doctor", "诊断"),
    KeyImport => ("import", "导入"),
    KeyExport => ("export", "导出"),
    KeySettings => ("settings", "设置"),
    KeyUninstall => ("uninstall", "卸载"),
    KeyRefresh => ("refresh", "刷新"),
    KeyHelp => ("help", "帮助"),
    KeyHelpMore => ("help/more", "帮助/更多"),
    KeyMessages => ("msg", "消息"),
    KeyLanguage => ("lang", "语言"),
    KeyQuit => ("quit", "退出"),
    KeyField => ("field", "字段"),
    KeySave => ("save", "保存"),
    KeyCancel => ("cancel", "取消"),
    KeyAbandonPreview => ("abandon preview", "放弃预览"),
    KeySelect => ("select", "选择"),
    KeyEnable => ("enable", "启用"),
    KeyAdd => ("add", "添加"),
    KeyReorder => ("reorder", "排序"),
    KeyToggle => ("toggle", "切换"),
    KeyAdvanced => ("advanced", "高级"),
    KeyMode => ("mode", "模式"),
    KeyScroll => ("scroll", "滚动"),
    KeyPage => ("page", "翻页"),
    KeyEnds => ("ends", "首尾"),
    KeyShell => ("shell", "Shell"),
    KeyBack => ("back", "返回"),
    KeyRescan => ("rescan", "重新扫描"),
    KeyRetryFailed => ("retry failed", "重试失败项"),
    KeyPreviewApply => ("preview/apply", "预览/应用"),
    KeyPaths => ("paths", "路径"),
    KeyDefaults => ("defaults", "默认值"),
    KeyDisable => ("disable", "禁用"),
    KeyInstallRepair => ("install/repair", "安装/修复"),
    KeyRemoveLoader => ("remove loader", "移除加载器"),
    KeyUninstallRetain => ("retain", "保留"),
    KeyUninstallPurge => ("purge", "清除"),
    KeyUninstallContinue => ("preview", "预览"),
    KeyUninstallConfirm => ("confirm uninstall (!)", "确认卸载 (!)"),
    KeyUninstallContinuePurge => ("continue to purge (!)", "继续清除 (!)"),
    KeyUninstallConfirmPurge => ("confirm purge (!)", "确认清除 (!)"),
    KeySkip => ("skip", "跳过"),
    KeySkipBack => ("skip/back", "跳过/返回"),
    KeyApply => ("apply", "应用"),
    KeyClear => ("clear", "清除"),
    KeyTypeToSearch => ("to search", "搜索"),
    KeySearchSettings => ("settings", "设置"),
    KeyShellPanel => ("shell panel", "Shell 面板"),
    KeyOverwriteBack => ("back", "返回"),
    KeyConfirmDelete => ("confirm delete", "确认删除"),
    KeyDiscardAndQuit => ("discard and quit", "放弃并退出"),
    KeyKeepEditing => ("keep editing", "继续编辑"),
    KeyDiscard => ("discard", "放弃"),
    KeyTypeNewName => ("type a new name", "输入新名称"),
    KeyRenameAction => ("rename", "重命名"),
    KeyDiscardDraft => ("discard draft", "放弃草稿"),
    KeyRecreate => ("recreate alias", "重建别名"),
    KeyReloadLatest => ("reload latest", "加载最新"),
    KeyOverwriteExplicit => ("overwrite (explicit)", "覆盖（显式）"),
    KeyKeepDraft => ("keep editing", "继续编辑"),
    KeyIgnoreSession => ("ignore session", "本次忽略"),
    KeyDisableDismiss => ("disable/dismiss", "禁用/忽略"),
    KeyClose => ("close", "关闭"),
    KeyEnableSetup => ("enable/setup", "启用/设置"),
    KeyKeepDraftNotSaved => ("keep draft (not saved)", "保留草稿（未保存）"),
    KeyCloseModal => ("close", "关闭"),
    KeyTypeSearch => ("type", "输入"),
    KeyEnterApply => ("apply", "应用"),
    KeyEscClear => ("clear", "清除"),
    KeyOpenShellPanel => ("opens shell panel", "打开 Shell 面板"),
    KeyLeftRightToggle => ("Left/Right or Space toggle", "左右键或 Space 切换"),
    KeyConflictStrategy => ("conflict strategy", "冲突策略"),
    KeyRetry => ("retry failed", "重试失败项"),
    KeyRetryAction => ("retry", "重试"),
    KeyScrollDown => ("scroll", "滚动"),
    KeyTypeFilePath => ("type a file path", "输入文件路径"),
    KeyEnterPreview => ("preview", "预览"),
    KeyEnterExport => ("export", "导出"),
    KeyOverwrite => ("overwrite", "覆盖"),
    KeyConfirmNote => ("Type to filter; Enter applies, Esc clears.", "输入以筛选；Enter 应用，Esc 清除。"),
    KeyFilterInput => ("type", "输入"),
    FooterImportBusyNote => ("preview in progress...", "正在预览..."),
    FooterImportConfirmBusyNote => ("import in progress...", "正在导入..."),
    FooterExportBusyNote => ("export in progress...", "正在导出..."),
    KeyReenableSetup => ("re-enable/setup", "重新启用/设置"),
    KeyAFilePath => ("a file path", "文件路径"),
    KeySpaceToggle => ("toggle", "切换"),
    KeySelectMode => ("select", "多选"),
    KeyMark => ("mark", "标记"),
    KeySelectAll => ("all visible", "全选可见"),
    KeyExitSelect => ("exit", "退出"),
    KeyAddTag => ("add tag", "加标签"),
    KeyRemoveTag => ("remove tag", "去标签"),
    TargetSummaryCd => ("cd {}", "cd {}"),
    TargetSummaryArgOne => (" +{} arg", " +{} 个参数"),
    TargetSummaryArgs => (" +{} args", " +{} 个参数"),
    KeyConfirmDeleteLabel => ("confirm delete (!)", "确认删除 (!)"),
    KeySwitchField => ("switch field", "切换字段"),
    KeyNextOrConfirm => ("next/confirm", "下一个/确认"),
    KeyContinue => ("continue", "继续"),
    KeySyncReport => ("sync report", "同步报告"),

    // ── Modals ───────────────────────────────────────────────────────
    ModalConfirmDeleteTitle => ("Delete alias", "删除别名"),
    ModalConfirmDeleteQuestion => ("Delete \"{}\"?", "删除“{}”？"),
    ModalAffectedShells => ("Affected shells ({}): {}", "受影响的 Shell（{}）：{}"),
    ModalTombstones => ("Tombstones: retire \"{}\" for each affected shell at revision {}.", "墓碑：在每个受影响的 Shell 中退役“{}”（修订 {}）。"),
    ModalDeleteWarning => ("Next sync removes the managed definitions; target executable/files are NOT deleted.", "下次同步会移除受管定义；目标可执行文件/文件不会被删除。"),
    ModalConfirmDeleteKeysLabel => ("confirm", "确认"),
    ModalConfirmBulkDeleteTitle => ("Delete {} aliases", "删除 {} 个别名"),
    ModalConfirmBulkDeleteQuestion => ("Delete {} selected aliases?", "删除所选的 {} 个别名？"),
    ModalBulkNameLine => ("  - {}  shells: {}  tombstone rev {} -> {}", "  - {}  Shell：{}  墓碑修订 {} -> {}"),
    ModalBulkMoreNames => ("  +{} more", "  另有 {} 个"),
    ModalBulkTombstones => ("Tombstones: {} entries at revision+1 per record (revisions {}..{}).", "墓碑：共 {} 个条目，每条记录修订 +1（修订 {}..{}）。"),
    ModalBulkTagLabel => ("Tags (comma-separated): ", "标签（逗号分隔）："),
    ModalBulkTagTargets => ("Targets: {} selected alias(es)", "目标：已选 {} 个别名"),
    ModalBulkTagPreview => ("[ok] tags to apply: {}", "[ok] 将应用标签：{}"),
    ModalBulkTagEmptyHint => ("enter at least one non-empty tag (comma-separated)", "请输入至少一个非空标签（逗号分隔）"),
    ModalBulkTagHint => ("Applies per alias with a revision check.", "逐个别名应用并检查修订。"),
    ModalUnsavedTitle => ("Unsaved changes", "未保存的更改"),
    ModalUnsavedBody => ("The editor has unsaved changes.", "编辑器有未保存的更改。"),
    ModalDiscardTitle => ("Discard changes", "放弃更改"),
    ModalDiscardBody => ("Discard the unsaved edit?", "放弃未保存的编辑？"),
    ModalNewNameLabel => ("New name: ", "新名称："),
    ModalNameAccepted => ("name accepted by core validation", "核心校验已接受此名称"),
    ModalRenameKeys => ("The old name is retired for its shells.", "旧名称会为其 Shell 退役。"),
    ModalRenameTitle => ("Rename {}", "重命名 {}"),
    ModalDeletedTitle => ("Record deleted elsewhere", "记录已在其他地方被删除"),
    ModalDeletedBody => ("{} was deleted in another front end.", "{} 已在另一个前端中被删除。"),
    ModalDraftNotSaved => ("The draft is NOT saved. Choose explicitly:", "草稿未保存。请明确选择："),
    ModalDiscardDraftOption => ("discard the draft and go back", "放弃草稿并返回"),
    ModalRecreateOption => ("recreate the alias from this draft", "从此草稿重建别名"),
    ModalTagFilterTitle => ("Tag filter", "标签筛选"),
    ModalConflictBody => ("{} was modified in another front end (revision {}).", "{} 已在另一个前端中被修改（修订 {}）。"),
    ModalChangedFields => ("Changed fields (stored -> external):", "已更改字段（已存储 -> 外部）："),
    ModalConflictChoose => ("Your draft is NOT saved. Choose explicitly:", "草稿未保存。请明确选择："),
    ModalReloadLatestOption => ("reload latest (discards draft)", "加载最新（放弃草稿）"),
    ModalDiscardDraftGoBack => ("discard draft and go back", "放弃草稿并返回"),
    ModalOverwriteOption => ("overwrite with this draft (explicit)", "用此草稿覆盖（显式）"),
    ModalKeepEditingOption => ("keep editing without saving", "继续编辑但不保存"),
    ModalConflictTitle => ("Record changed elsewhere", "记录已在其他地方更改"),
    ConflictChooseKeys => ("Choose r reload, d discard, o overwrite, or Esc keep editing.", "请选择 r 加载最新、d 放弃、o 覆盖，或 Esc 继续编辑。"),
    ConflictKeptEditing => ("conflict not resolved; draft kept and not saved", "冲突未解决；草稿已保留且未保存"),
    ModalShellNoticeTitle => ("Shell integration", "Shell 集成"),
    ModalShellNoticeHeading => ("Shell integration needs attention (one-time notice).", "Shell 集成需要处理（一次性通知）。"),
    ModalShellNoticeInvalid => ("{} integration is invalid: loader missing/unavailable or executable gone", "{} 集成无效：加载器缺失/不可用，或可执行文件不存在"),
    ModalShellNoticeDetected => ("{} was detected but is not enabled", "检测到 {}，但尚未启用"),
    ModalShellNoticeConsequence => ("Disable/dismiss changes persist in config.toml; ignore applies to this session only.", "禁用/忽略更改会持久化到 config.toml；本次忽略仅对当前会话生效。"),
    ModalShellPreflightHeading => ("Not saved: a target shell cannot load this alias yet.", "未保存：目标 Shell 尚无法加载此别名。"),
    ModalShellPreflightHint1 => ("The draft is kept. Opening the shared enable/setup flow can make the target shell load this alias.", "草稿已保留。打开共享的启用/设置流程可让目标 Shell 加载此别名。"),
    ModalShellPreflightHint2 => ("The draft stays unsaved until that flow succeeds.", "在该流程成功前草稿保持未保存。"),
    ModalShellPreflightTitle => ("Shell preflight blocked the save", "Shell 预检阻止了保存"),
    ModalDiffName => ("name", "名称"),
    ModalDiffDescription => ("description", "描述"),
    ModalDiffTargetType => ("target type", "目标类型"),
    ModalDiffExecutable => ("executable", "可执行文件"),
    ModalDiffFixedArgs => ("fixed args", "固定参数"),
    ModalDiffPassArgs => ("pass args", "传递参数"),
    ModalDiffWorkingDir => ("working dir", "工作目录"),
    ModalDiffEnv => ("env", "环境变量"),
    ModalDiffMasked => ("masked", "已隐藏"),
    ModalDiffEnvChanged => ("changed +[{}] -[{}]", "已更改 +[{}] -[{}]"),
    ModalDiffShells => ("shells", "Shell"),
    ModalDiffTags => ("tags", "标签"),
    ModalDiffPathMode => ("path mode", "路径模式"),
    ModalDiffRestriction => ("restriction", "限制"),
    ModalDiffEnabled => ("enabled", "已启用"),
    ModalDiffIdentical => ("  fields are identical; only revision/metadata changed", "  字段完全相同；仅修订/元数据发生变化"),
    ModalMessageCloseKey => ("Enter/Esc close", "Enter/Esc 关闭"),

    // ── App status / errors / logic messages ─────────────────────────
    UnsupportedLanguage => ("unsupported language: {}", "不支持的语言：{}"),
    NonInteractiveTerminal => ("the TUI requires an interactive terminal (stdin and stdout must both be TTYs); use the non-interactive CLI commands instead", "TUI 需要交互式终端（stdin 和 stdout 都必须是 TTY）；请改用非交互 CLI 命令"),
    ErrSyncLockUnavailable => ("sync lock unavailable: {}", "同步锁不可用：{}"),
    ErrCannotInspectJournal => ("cannot inspect the journal: {}", "无法检查日志文件：{}"),
    RecoveredInterruptedSync => ("recovered an interrupted sync; verify with Doctor and sync again", "已恢复中断的同步；请用诊断（Doctor）验证并重新同步"),
    JournalRecoveryFailed => ("pending sync journal could not be recovered: {}; run Doctor", "待处理的同步日志无法恢复：{}；请运行诊断（Doctor）"),
    ConfigReadForShellIntegrationFailed => ("could not read config.toml for shell integration: {}", "无法读取用于 Shell 集成的 config.toml：{}"),
    ShellNotConfigured => ("shell integration is not configured; press S to open settings and enable a shell", "Shell 集成尚未配置；按 S 打开设置并启用一个 Shell"),
    ShellDetectionSkippedConfig => ("shell detection skipped: config.toml could not be read ({})", "已跳过 Shell 检测：无法读取 config.toml（{}）"),
    ShellSetupOpenFailed => ("could not open shell integration: {}", "无法打开 Shell 集成：{}"),
    ShellReady => ("shell integration ready; reload is still manual\n{}", "Shell 集成已就绪；仍需手动重载\n{}"),
    ShellPartiallyUpdated => ("shell integration partially updated; some shells failed and may still not load aliases\n{}", "Shell 集成部分更新；部分 Shell 失败，可能仍无法加载别名\n{}"),
    ShellSetupDidNotComplete => ("shell setup did not complete; nothing was reported as ready\n{}", "Shell 设置未完成；未报告任何 Shell 就绪\n{}"),
    ShellSkipped => ("shell integration skipped; add/edit is blocked until a shell is enabled in Settings (S)", "已跳过 Shell 集成；在设置（S）中启用 Shell 之前，新增/编辑会被阻止"),
    ShellSkippedConfigSaveFailed => ("shell integration skipped, but config.toml could not be saved: {}; the wizard may appear again", "已跳过 Shell 集成，但无法保存 config.toml：{}；向导可能会再次出现"),
    ShellUpdatedSaveAgain => ("shell integration updated; press Ctrl+S to save the alias again", "Shell 集成已更新；请按 Ctrl+S 重新保存别名"),
    ShellSomeUpdatedFailed => ("some shells were updated, but others failed; press Ctrl+S to re-check the draft\n{}", "部分 Shell 已更新，但其他 Shell 失败；请按 Ctrl+S 重新检查草稿\n{}"),
    ShellSetupDidNotCompleteDraftKept => ("shell setup did not complete; the draft is kept and nothing was saved\n{}", "Shell 设置未完成；草稿已保留，未保存任何内容\n{}"),
    ShellSetupClosedDraftKept => ("shell setup closed; the draft is kept and nothing was saved", "Shell 设置已关闭；草稿已保留，未保存任何内容"),
    ShellIntegrationUpdated => ("shell integration updated", "Shell 集成已更新"),
    ShellIntegrationFinishedWithErrors => ("shell integration finished with errors\n{}", "Shell 集成完成但存在错误\n{}"),
    ShellIntegrationClosed => ("shell integration closed", "Shell 集成已关闭"),
    RefreshFailed => ("refresh failed: {}", "刷新失败：{}"),
    RefreshedNoExternal => ("refreshed; no external changes", "已刷新；没有外部变更"),
    RefreshedExternalApplied => ("refreshed; external changes applied from the shared database", "已刷新；已应用共享数据库中的外部变更"),
    RefreshedLanguageOnly => ("refreshed; language updated to {} ({})", "已刷新；语言已更新为 {}（{}）"),
    RefreshedExternalWithLanguage => ("refreshed; external changes applied from the shared database; language updated to {} ({})", "已刷新；已应用共享数据库中的外部变更；语言已更新为 {}（{}）"),
    ChangedExternalSavingAsks => ("records changed in another front end; saving will ask before overwriting", "记录已在另一个前端中更改；保存时会先询问再覆盖"),
    ChangedExternalListRefreshed => ("records changed in another front end; list refreshed", "记录已在另一个前端中更改；列表已刷新"),
    FuzzySearchOn => ("fuzzy search on", "模糊搜索已开启"),
    FuzzySearchOff => ("fuzzy search off", "模糊搜索已关闭"),
    FuzzySearchStatus => ("fuzzy search {}", "模糊搜索{}"),
    FiltersCleared => ("filters cleared; showing all aliases", "筛选已清除；显示全部别名"),
    HelpTitle => ("Help", "帮助"),
    StatusHistoryTitle => ("Messages", "消息"),
    NoTagsInDatabase => ("no tags in the database", "数据库中没有标签"),
    SortAscendingStatus => ("sort: {} (ascending)", "排序：{}（升序）"),
    SortStatus => ("sort: {} ({})", "排序：{}（{}）"),
    Ascending => ("ascending", "升序"),
    Descending => ("descending", "降序"),
    SortName => ("name", "名称"),
    SortUpdatedAt => ("updated_at", "更新时间"),
    SortCreatedAt => ("created_at", "创建时间"),
    SortTargetType => ("target_type", "目标类型"),
    SortEnabled => ("enabled", "启用状态"),
    FilterSearch => ("search: {}", "搜索：{}"),
    FilterTags => ("tags: {}", "标签：{}"),
    FilterSort => ("sort: {}{}", "排序：{}{}"),
    FilterDescendingSuffix => (" desc", " 降序"),
    FilterFuzzy => ("fuzzy", "模糊"),
    FilterSummarySeparator => ("  ", "  "),
    SaveOrDiscardSettingsFirst => ("save or discard settings first; the shell panel keeps the shared config consistent", "请先保存或放弃设置；Shell 面板需要共享配置保持一致"),
    AnotherJobImportPreviewNotStarted => ("another background job is running; import preview was not started", "另一个后台任务正在运行；未启动导入预览"),
    BackgroundJobRunning => ("a background job is already running", "已有后台任务正在运行"),
    ReadingImportFile => ("reading and validating the import file...", "正在读取并校验导入文件..."),
    ImportPreviewAbandoned => ("import preview abandoned; its result will be ignored", "已放弃导入预览；其结果将被忽略"),
    ImportPreviewWorkerFailed => ("could not start the import preview worker", "无法启动导入预览工作线程"),
    ImportWorkerFailed => ("could not start the import worker", "无法启动导入工作线程"),
    ImportingRecords => ("importing accepted records in one transaction...", "正在一个事务中导入已接受的记录..."),
    ExportingAliases => ("exporting aliases...", "正在导出别名..."),
    ExportWorkerFailed => ("could not start the export worker", "无法启动导出工作线程"),
    NoShellsForAlias => ("this alias has no shells", "此别名没有目标 Shell"),
    DeleteCancelled => ("delete cancelled", "已取消删除"),
    QuitCancelled => ("quit cancelled", "已取消退出"),
    ModalBusyQuitTitle => ("Job still running", "后台任务仍在运行"),
    ModalBusyQuitBodyReadOnly => ("{} is still running. Quitting discards its result; nothing is written.", "{} 仍在运行。退出将放弃其结果，不会写入任何内容。"),
    ModalBusyQuitBodyWrite => ("{} is writing data. It must finish before the TUI can exit safely.", "{} 正在写入数据。必须等待其完成才能安全退出 TUI。"),
    ModalBusyQuitWait => ("wait and quit", "等待并退出"),
    ModalBusyQuitDiscard => ("discard result and quit", "放弃结果并退出"),
    ModalBusyQuitKeep => ("keep working", "继续工作"),
    WaitingForJobQuit => ("Waiting for {} to finish before quitting...", "正在等待 {} 完成后再退出..."),
    SyncReportStashHint => ("Press F6 to view the sync report.", "按 F6 查看同步报告。"),
    SyncFinishedAway => ("Sync finished; press F6 to view the sync report.", "同步完成；按 F6 查看同步报告。"),
    SyncFailedAway => ("Sync finished with failures; press F6 to view the sync report.", "同步完成但存在失败；按 F6 查看同步报告。"),
    SyncLoaderWarningAway => ("Sync wrote files but a loader is missing; press F6 to view the sync report.", "同步已写入文件但缺少加载器；按 F6 查看同步报告。"),
    LocalChangesDiscarded => ("local changes discarded", "已放弃本地更改"),
    KeptLocalChanges => ("kept local changes", "已保留本地更改"),
    RenameBlocked => ("rename blocked: {}", "重命名被阻止：{}"),
    RenameCancelled => ("rename cancelled", "已取消重命名"),
    DeletedExternallyDraftDiscarded => ("{} was deleted externally; draft discarded", "{} 已被外部删除；草稿已放弃"),
    TagFilterCleared => ("tag filter cleared", "标签筛选已清除"),
    TagFilterStatus => ("tag filter: {}", "标签筛选：{}"),
    TagFilterUnchanged => ("tag filter unchanged", "标签筛选未更改"),
    TagCountsFailed => ("could not load tag counts: {}", "无法加载标签计数：{}"),
    SelectionModeStatus => ("multi-select mode: Space marks the current row, a selects all visible, Esc exits", "多选模式：Space 标记当前行，a 全选可见，Esc 退出"),
    SelectionExited => ("multi-select mode exited; selection cleared", "已退出多选模式；选择已清除"),
    SelectionHeader => ("selected: {}", "已选：{}"),
    SelectedCount => ("selected {}", "已选 {}"),
    SelectionAllStatus => ("selected {} alias(es)", "已选择 {} 个别名"),
    NoAliasesMarked => ("no aliases marked; press Space to mark rows", "未标记任何别名；按 Space 标记行"),
    BulkEnableTitle => ("Bulk enable", "批量启用"),
    BulkDisableTitle => ("Bulk disable", "批量禁用"),
    BulkDeleteTitle => ("Bulk delete", "批量删除"),
    BulkAddTagTitle => ("Bulk add tag", "批量添加标签"),
    BulkRemoveTagTitle => ("Bulk remove tag", "批量移除标签"),
    BulkResultTitle => ("{} results", "{}结果"),
    BulkSummary => ("updated {}  skipped {}  failed {}", "已更新 {}  已跳过 {}  失败 {}"),
    BulkSyncNote => ("auto-sync: {}", "自动同步：{}"),
    BulkItemUpdated => ("updated", "已更新"),
    BulkItemSkipped => ("skipped ({})", "已跳过（{}）"),
    BulkSkipAlreadyEnabled => ("already enabled", "已启用"),
    BulkSkipAlreadyDisabled => ("already disabled", "已禁用"),
    BulkSkipTagAlreadyPresent => ("tag already present", "标签已存在"),
    BulkSkipTagNotPresent => ("tag not present", "标签不存在"),
    BulkItemConflict => ("conflict: {}", "冲突：{}"),
    BulkItemNotFound => ("not found", "未找到"),
    BulkItemError => ("error: {}", "错误：{}"),
    BulkResultStatus => ("{}: updated {}, skipped {}, failed {}; {}", "{}：已更新 {}，已跳过 {}，失败 {}；{}"),
    BulkNoSyncNeeded => ("no successful changes; auto-sync skipped", "没有成功更改；已跳过自动同步"),
    BulkSyncCompleted => ("synced {} shell(s); reload is still manual", "已同步 {} 个 Shell；仍需手动重载"),
    BulkSyncLoaderMissing => ("synced {} shell(s); no loader for {}", "已同步 {} 个 Shell；以下 Shell 未安装加载器：{}"),
    BulkSyncFailed => ("auto-sync finished with failures; press s to retry", "自动同步完成但存在失败；按 s 重试"),
    BulkSyncError => ("auto-sync failed: {}; press s to retry", "自动同步失败：{}；按 s 重试"),
    BulkDeleteCancelled => ("bulk delete cancelled", "已取消批量删除"),
    BulkTagCancelled => ("bulk tag change cancelled", "已取消批量标签更改"),
    BulkTagEmpty => ("enter at least one non-empty tag (comma-separated)", "请输入至少一个非空标签（逗号分隔）"),
    ReasonBulkEnable => ("bulk enable", "批量启用"),
    ReasonBulkDisable => ("bulk disable", "批量禁用"),
    ReasonBulkDelete => ("bulk delete", "批量删除"),
    ReasonBulkAddTag => ("bulk add tag", "批量添加标签"),
    ReasonBulkRemoveTag => ("bulk remove tag", "批量移除标签"),
    LoadedLatestDiscardedLocal => ("loaded the latest revision; local changes were discarded", "已加载最新修订；本地更改已放弃"),
    ConflictUnresolved => ("conflict not resolved: reload, discard, or explicitly overwrite", "冲突未解决：请加载最新、放弃或显式覆盖"),
    EnableShellThenSave => ("enable the target shell, then press Ctrl+S to save the draft again", "请启用目标 Shell，然后按 Ctrl+S 再次保存草稿"),
    NotSavedShellStillDisabled => ("not saved; the draft is kept and the target shell is still not enabled", "未保存；草稿已保留，目标 Shell 仍未启用"),
    ShellNoticeClosedSession => ("shell notice closed for this session", "本次会话已关闭 Shell 通知"),
    ShellIgnoredSession => ("{} ignored for this session", "本次会话已忽略 {}"),
    ShellActionDisabled => ("{} disabled", "{} 已禁用"),
    ShellActionDismissed => ("{} dismissed", "{} 已忽略"),
    ShellNoticeActionFailed => ("shell notice action failed: {}", "Shell 通知操作失败：{}"),
    SaveAlreadyInProgress => ("save already in progress", "保存已在进行中"),
    StatusSavingAlias => ("saving {}...", "正在保存 {}..."),
    StatusDeletingAlias => ("deleting {}...", "正在删除 {}..."),
    StatusRenamingAlias => ("renaming {}...", "正在重命名 {}..."),
    StatusTogglingAlias => ("updating {}...", "正在更新 {}..."),
    WriteWorkerStartFailed => ("could not start the background write worker", "无法启动后台写入工作线程"),
    ConfigReadForPreflightFailed => ("not saved: could not read config.toml for shell preflight: {}", "未保存：无法读取用于 Shell 预检的 config.toml：{}"),
    PreflightBlockedStatus => ("not saved: {}. Enable a target shell in the setup screen", "未保存：{}。请在设置界面启用目标 Shell"),
    PreflightFailed => ("not saved: shell preflight failed: {}", "未保存：Shell 预检失败：{}"),
    SavedStatus => ("saved {} (revision {}); {}", "已保存 {}（修订 {}）；{}"),
    ConflictNotSaved => ("not saved: {}. Choose reload, discard, or overwrite", "未保存：{}。请选择加载最新、放弃或覆盖"),
    DeletedExternallyRecreate => ("{} was deleted in another front end; discard the draft or recreate it", "{} 已在另一个前端中被删除；请放弃草稿或重建"),
    NotSaved => ("not saved: {}", "未保存：{}"),
    JobRunningBeforeWrite => ("a background job is running; wait for it to finish before writing", "后台任务正在运行；请等待其完成后再写入"),
    DeletedStatus => ("deleted {}; {}", "已删除 {}；{}"),
    AliasAlreadyDeleted => ("alias was already deleted", "别名已被删除"),
    NotDeletedConflict => ("not deleted: {}. Refresh and try again", "未删除：{}。请刷新后重试"),
    NotDeleted => ("not deleted: {}", "未删除：{}"),
    AliasNameExists => ("alias name already exists: {}", "别名名称已存在：{}"),
    PowerShellCaseFoldConflict => ("PowerShell case-fold alias conflict", "PowerShell 大小写折叠别名冲突"),
    RenameNoOp => ("{} already has this name; no rename performed", "{} 已经使用此名称；未执行重命名"),
    RenamedStatus => ("renamed {} to {}; {}", "已将 {} 重命名为 {}；{}"),
    NotRenamedConflict => ("not renamed: {}. Refresh and try again", "未重命名：{}。请刷新后重试"),
    NotRenamedDeleted => ("not renamed: the alias was deleted in another front end; list refreshed", "未重命名：别名已在另一个前端中被删除；列表已刷新"),
    NotRenamed => ("not renamed: {}", "未重命名：{}"),
    EnableWord => ("enabled", "已启用"),
    DisableWord => ("disabled", "已禁用"),
    EnabledNamed => ("enabled {}", "已启用 {}"),
    DisabledNamed => ("disabled {}", "已禁用 {}"),
    ToggleStatus => ("{} {}; {}", "{} {}；{}"),
    NotChanged => ("not changed: {}", "未更改：{}"),
    NoTargetShellsSync => ("no target shells to sync", "没有需要同步的目标 Shell"),
    AutoSyncConfigReadFailed => ("saved, but config.toml could not be read for auto-sync ({}); press s to sync", "已保存，但无法读取用于自动同步的 config.toml（{}）；按 s 同步"),
    AutoSyncOff => ("auto-sync is off; press s to sync", "自动同步已关闭；按 s 同步"),
    AutoSyncBusy => ("auto-sync skipped because another background job is running; press s to sync", "另一个后台任务正在运行，已跳过自动同步；按 s 同步"),
    AutoSyncStarted => ("auto-syncing {} shell(s) in the background; the database is already committed", "正在后台自动同步 {} 个 Shell；数据库已提交"),
    AutoSyncStartFailed => ("could not start auto-sync; press s to sync", "无法启动自动同步；按 s 同步"),
    ImportedAutoSyncConfigReadFailed => ("imported, but config.toml could not be read for auto-sync ({}); press s to sync", "已导入，但无法读取用于自动同步的 config.toml（{}）；按 s 同步"),
    AutoSyncAllStarted => ("auto-syncing all referenced shells in the background", "正在后台自动同步所有引用的 Shell"),
    SyncJobBusy => ("another background job is running; wait for it to finish", "另一个后台任务正在运行；请等待其完成"),
    SyncingStatus => ("syncing in the background; the sync lock is held by core", "正在后台同步；同步锁由核心持有"),
    SyncWorkerFailed => ("could not start the sync worker", "无法启动同步工作线程"),
    NoFailedShells => ("no failed shells to retry", "没有需要重试的失败 Shell"),
    RetryingFailedShells => ("retrying {} failed shell(s): {}", "正在重试 {} 个失败 Shell：{}"),
    RetryWorkerFailed => ("could not start the retry worker", "无法启动重试工作线程"),
    RunningDiagnostics => ("running read-only diagnostics...", "正在运行只读诊断..."),
    DoctorRunAbandoned => ("diagnostics abandoned; their result will be ignored", "已放弃诊断；其结果将被忽略"),
    DoctorWorkerFailed => ("could not start the doctor worker", "无法启动诊断工作线程"),
    AutoSyncAfterReasonFailed => ("auto-sync after {} finished with failures; the database save is committed; press s to retry", "{}后的自动同步完成但存在失败；数据库保存已提交；按 s 重试"),
    AutoSyncAfterReasonLoaderMissing => ("auto-sync after {} wrote {} shell(s), but no loader is installed for {}; new terminals will not load aliases", "{}后的自动同步写入了 {} 个 Shell，但以下 Shell 未安装加载器：{}；新终端将无法加载别名"),
    AutoSyncAfterReasonSynced => ("auto-sync after {} synced {} shell(s); run the shown reload command in this terminal", "{}后的自动同步已同步 {} 个 Shell；请在此终端运行显示的加载命令"),
    SyncFailedEditorKept => ("sync finished with failures; editor kept; reload is still manual", "同步完成但存在失败；编辑器已保留；仍需手动重载"),
    SyncedEditorKept => ("synced {} shell(s); editor kept; reload is still manual", "已同步 {} 个 Shell；编辑器已保留；仍需手动重载"),
    RetryFailedReloadManual => ("retry finished with failures; reload is still manual", "重试完成但存在失败；仍需手动重载"),
    SyncFailedReloadManual => ("sync finished with failures; generated files may be stale; reload is still manual", "同步完成但存在失败；生成文件可能已过期；仍需手动重载"),
    RetriedFailedShells => ("retried {} failed shell(s); successful shells were not rewritten; reload is still manual", "已重试 {} 个失败 Shell；成功的 Shell 未被重写；仍需手动重载"),
    SyncedShells => ("synced {} shell(s); run the shown reload command in this terminal", "已同步 {} 个 Shell；请在此终端运行显示的加载命令"),
    AutoSyncFailedAfterCommit => ("the database save after {} is committed, but auto-sync failed: {}; press s to retry", "{}后的数据库保存已提交，但自动同步失败：{}；按 s 重试"),
    SyncFailedError => ("sync failed: {}. Another process may hold the sync lock", "同步失败：{}。另一个进程可能持有同步锁"),
    DoctorFinished => ("doctor finished with {} finding(s)", "诊断完成，共 {} 个问题"),
    DoctorFailedStatus => ("doctor failed: {}", "诊断失败：{}"),
    ImportPreviewCounts => ("import preview: imported={} skipped={} unsupported={} warnings={}", "导入预览：已导入={} 已跳过={} 不支持={} 警告={}"),
    ImportPreviewFailed => ("import preview failed: {}", "导入预览失败：{}"),
    NoImportedRecordsSyncSkipped => ("no imported records; sync skipped", "没有已导入的记录；已跳过同步"),
    ImportedCountsStatus => ("imported {} alias(es); skipped={} unsupported={} warnings={} (single transaction); {}", "已导入 {} 个别名；已跳过={} 不支持={} 警告={}（单一事务）；{}"),
    ImportFailed => ("import failed: {}", "导入失败：{}"),
    ExportedStatus => ("exported {} alias(es) to {} ({})", "已导出 {} 个别名到 {}（{}）"),
    ExportFailed => ("export failed: {}", "导出失败：{}"),
    BackgroundJobFailed => ("background job failed: {}", "后台任务失败：{}"),
    LoaderOperationStatus => ("{} loader {} ({})", "{} 加载器{}（{}）"),
    LoaderUpdated => ("updated", "已更新"),
    LoaderUnchanged => ("unchanged", "未更改"),
    LoaderOperationFailed => ("loader operation failed: {}", "加载器操作失败：{}"),
    LanguageSetStatus => ("language set to {} ({}); shared config.toml updated", "语言已设置为 {}（{}）；共享 config.toml 已更新"),
    LanguageSaveFailed => ("could not save language setting: {}", "无法保存语言设置：{}"),
    LanguageSwitchedSettings => ("language set to {} ({}); shared config.toml updated", "语言已设置为 {}（{}）；共享 config.toml 已更新"),

    // ── Data layer, background jobs and transfer error strings ───────
    DataGeneratedDisabled => ("not generated (alias disabled)", "未生成（别名已禁用）"),
    DataGeneratedDisabledNeedsSync => ("not generated (alias disabled); generated file needs sync", "未生成（别名已禁用）；生成文件需要同步"),
    DataGeneratedFailed => ("failed: {}", "失败：{}"),
    DataGeneratedUnknownError => ("unknown error", "未知错误"),
    DataGeneratedNotSynced => ("not synced yet", "尚未同步"),
    DataGeneratedUpToDate => ("up to date", "已是最新"),
    DataGeneratedFileMissing => ("file missing (needs sync)", "文件缺失（需要同步）"),
    DataGeneratedUnreadable => ("file unreadable (run Doctor)", "文件无法读取（请运行诊断）"),
    DataGeneratedRenderFailed => ("render failed (run Doctor)", "渲染失败（请运行诊断）"),
    DataGeneratedStale => ("stale content or checksum mismatch (needs sync / run Doctor)", "内容或校验和过期（需要同步 / 运行诊断）"),
    DataLoaderNotChecked => ("not checked", "未检查"),
    DataLoaderSharedPath => ("shared profile: only one shell can load", "共享配置文件：只能为一个 Shell 加载"),
    DataLoaderUnsupported => ("no profile for this shell on this platform", "此平台上此 Shell 没有配置文件"),
    DataLoaderError => ("error ({})", "错误（{}）"),
    DataLoaderInstalledWithPath => ("installed ({})", "已安装（{}）"),
    DataLoaderInstalled => ("installed", "已安装"),
    DataLoaderNotInstalled => ("not installed", "未安装"),
    DataLayerDb => ("1 DB: saved (revision {})", "1 DB：已保存（修订 {}）"),
    DataLayerGenerated => ("2 generated [{}]: {}", "2 生成文件 [{}]：{}"),
    DataLayerLoader => ("3 loader [{}]: {}", "3 加载器 [{}]：{}"),
    DataLayerCurrent => ("4 current shell: unknown (reload is never automatic)", "4 当前 Shell：未知（重载永远不会自动执行）"),
    DataCasefoldWarning => ("PowerShell case-fold conflict requires manual resolution: {}", "PowerShell 大小写折叠冲突需要手动解决：{}"),
    DataImportFileNotFound => ("file not found: {}", "未找到文件：{}"),
    DataImportPermissionDenied => ("permission denied reading {}", "读取 {} 时权限被拒绝"),
    DataImportPathIsDirectory => ("path is a directory: {}", "路径是目录：{}"),
    DataImportInvalidJson => ("invalid JSON export: {}", "无效的 JSON 导出：{}"),
    DataImportParseError => ("could not parse this file as an Alias Manager export: {}", "无法将此文件解析为 Alias Manager 导出文件：{}"),
    DataImportCouldNot => ("could not import {}: {}", "无法导入 {}：{}"),
    DataExportTargetDirMissing => ("target directory does not exist: {}", "目标目录不存在：{}"),
    DataExportPermissionDenied => ("permission denied writing {}", "写入 {} 时权限被拒绝"),
    DataExportTargetIsDirectory => ("target is a directory: {}", "目标是目录：{}"),
    DataExportSerializeFailed => ("could not serialize export: {}", "无法序列化导出：{}"),
    DataExportCouldNot => ("could not export to {}: {}", "无法导出到 {}：{}"),
    DataImportChangedSincePreview => ("import file changed since the preview; preview it again before importing", "导入文件在预览后已更改；请重新预览后再导入"),
    DataImportChangedWhileReading => ("import file changed while it was being read; preview it again before importing", "读取期间导入文件发生更改；请重新预览后再导入"),
    DataImportChangedWhilePreviewing => ("import file changed while it was being previewed; try again", "预览期间导入文件发生更改；请重试"),
    DataImportChangedBeforeTransaction => ("import file changed before the import transaction; preview it again", "导入事务开始前导入文件已更改；请重新预览"),
    DataImportReplacedAfterPreview => ("name was created or replaced after preview; skipped: {}", "该名称在预览后被创建或替换；已跳过：{}"),
    DataExportAlreadyExists => ("file already exists; overwrite was not confirmed: {}", "文件已存在；未确认覆盖：{}"),
    DataWorkerDisconnected => ("background worker disconnected before reporting", "后台工作线程在报告前断开连接"),
    DataWorkerPanicked => ("background worker panicked", "后台工作线程发生 panic"),
    JobSyncLabel => ("syncing", "正在同步"),
    JobSyncRetryLabel => ("retrying {} failed shell(s)", "正在重试 {} 个失败 Shell"),
    JobAutoSyncLabel => ("auto-syncing after {}", "自动同步（来自{}）"),
    JobDoctorLabel => ("running doctor", "正在运行诊断"),
    JobImportPreviewLabel => ("previewing import", "正在预览导入"),
    JobImportConfirmLabel => ("importing aliases", "正在导入别名"),
    JobExportLabel => ("exporting aliases", "正在导出别名"),
    JobLoaderInstallLabel => ("installing {} loader", "正在安装 {} 加载器"),
    JobLoaderUninstallLabel => ("removing {} loader", "正在移除 {} 加载器"),
    JobUninstallLabel => ("uninstall ({})", "卸载（{}）"),
    JobSaveAliasLabel => ("saving alias", "正在保存别名"),
    JobDeleteAliasLabel => ("deleting alias", "正在删除别名"),
    JobRenameAliasLabel => ("renaming alias", "正在重命名别名"),
    JobToggleAliasLabel => ("updating alias", "正在更新别名"),
    JobRefreshSnapshotLabel => ("refreshing snapshot", "正在刷新快照"),

    // ── Help screen (English preserves the established layout) ───────
    HelpLineTitle => ("Alias Manager TUI", "Alias Manager TUI"),
    HelpLineBrowse => ("BROWSE", "浏览"),
    HelpLineBrowse1 => ("  Up/Down or j/k    move        Enter   detail (narrow) / focus detail", "  Up/Down 或 j/k    移动        Enter   详情（窄屏）/ 聚焦详情"),
    HelpLineBrowse2 => ("  PageUp/PageDown   page        Home/End or g/G  first/last", "  PageUp/PageDown   翻页        Home/End 或 g/G  首项/末项"),
    HelpLineBrowse3 => ("  /                 search      F       toggle fuzzy search", "  /                 搜索        F       切换模糊搜索"),
    HelpLineBrowse4 => ("  n                 new         e       edit", "  n                 新建        e       编辑"),
    HelpLineBrowse5 => ("  r                 rename      Space   enable/disable", "  r                 重命名      Space   启用/禁用"),
    HelpLineBrowse6 => ("  d                 delete      s       sync (background)", "  d                 删除        s       同步（后台）"),
    HelpLineBrowse7 => ("  p                 preview     D       Doctor", "  p                 预览        D       诊断"),
    HelpLineBrowse8 => ("  t                 tag filter  o / O   cycle sort / toggle descending", "  t                 标签筛选    o / O   切换排序 / 升降序"),
    HelpLineBrowse9 => ("  R                 manual refresh        Esc     clear applied search/tag/sort filters", "  R                 手动刷新              Esc     清除已应用的搜索/标签/排序筛选"),
    HelpLineBrowse10 => ("  Tab               narrow: open/return detail, wide: switch focus    ?  help    L  toggle language  q / Ctrl+C  quit", "  Tab               窄屏：打开/返回详情，宽屏：切换焦点    ?  帮助    L  切换语言  q / Ctrl+C  退出"),
    HelpLineBulk => ("MULTI-SELECT (v)", "多选（v）"),
    HelpLineBulk1 => ("  v                 toggle multi-select mode (clears marks on exit)", "  v                 切换多选模式（退出时清除标记）"),
    HelpLineBulk2 => ("  Space             mark/unmark row     a  select all visible", "  Space             标记/取消标记行     a  全选可见"),
    HelpLineBulk3 => ("  e / u enable/disable   d delete (!)   t add tag   T remove tag   Esc exit", "  e / u 启用/禁用   d 删除 (!)   t 加标签   T 去标签   Esc 退出"),
    HelpLineEdit => ("EDIT", "编辑"),
    HelpLineEdit1 => ("  Tab/Shift+Tab     field       Ctrl+S  save      Esc  cancel", "  Tab/Shift+Tab     字段        Ctrl+S  保存      Esc  取消"),
    HelpLineEdit2 => ("  text fields: printable input, never shortcuts; Ctrl+W/U/K/A/E, Ctrl+Left/Right, Ctrl+Home/End edit/move", "  文本字段：可打印字符仅输入；Ctrl+W/U/K/A/E、Ctrl+Left/Right、Ctrl+Home/End 编辑/移动"),
    HelpLineEdit3 => ("  fixed args/tags/paths: a add, d delete, J/K reorder, Enter edit", "  固定参数/标签/路径：a 添加，d 删除，J/K 调整顺序，Enter 编辑"),
    HelpLineEdit4 => ("  environment: a add key, Enter edit value (sensitive values are masked)", "  环境变量：a 添加键，Enter 编辑值（敏感值已隐藏）"),
    HelpLineEdit5 => ("  Space/Enter toggles target type, shells, pass-args, path mode", "  Space/Enter 切换目标类型、Shell、传递参数、路径模式"),
    HelpLineEdit6 => ("  F3                show/hide advanced fields    Draft checks: validation/conflicts first; PgUp/PgDn scroll argv/notes", "  F3                显示/隐藏高级字段    草稿检查：校验/冲突置顶；PgUp/PgDn 滚动 argv/说明"),
    HelpLinePreview => ("PREVIEW / DOCTOR", "预览 / 诊断"),
    HelpLinePreview1 => ("  j/k PgUp/PgDn Home/End (g/G) scroll    Tab/[ ] preview shell    detail focus: Esc/Tab/Enter back", "  j/k PgUp/PgDn Home/End（g/G）滚动    Tab/[ ] 切换预览 Shell    详情焦点：Esc/Tab/Enter 返回"),
    HelpLinePreview2 => ("  preview: f toggles per-alias definition / whole shell file; rows show position", "  预览：f 切换单个别名定义 / 整个 Shell 文件；行号显示位置"),
    HelpLinePreview3 => ("  Doctor: j/k PgUp/PgDn Home/End scroll, s sync, r rescan, Esc back", "  诊断：j/k PgUp/PgDn Home/End 滚动，s 同步，r 重新扫描，Esc 返回"),
    HelpLinePreview4 => ("  Sync results: j/k PgUp/PgDn Home/End/g/G scroll; r retries only failed shells", "  同步结果：j/k PgUp/PgDn Home/End/g/G 滚动；r 仅重试失败 Shell"),
    HelpLineImport => ("IMPORT / EXPORT / SETTINGS", "导入 / 导出 / 设置"),
    HelpLineImport1 => ("  I: type a path, Enter previews, c changes conflict strategy, y imports, Esc cancels", "  I：输入路径，Enter 预览，c 更改冲突策略，y 导入，Esc 取消"),
    HelpLineImport2 => ("  X: type a path, Enter exports; an existing file requires y overwrite confirmation", "  X：输入路径，Enter 导出；已存在的文件需要 y 确认覆盖"),
    HelpLineImport3 => ("  S: Tab/Up/Down field, Left/Right/Space toggle, PgUp/PgDn/Home/End scroll, Ctrl+S save, Esc cancel", "  S：Tab/Up/Down 字段，Left/Right/Space 切换，PgUp/PgDn/Home/End 滚动，Ctrl+S 保存，Esc 取消"),
    HelpLineImport4 => ("  S -> shells.enabled opens the shell panel: Space select, Enter preview/apply, e paths,", "  S -> shells.enabled 打开 Shell 面板：Space 选择，Enter 预览/应用，e 路径，"),
    HelpLineImport5 => ("  c clear overrides (preview defaults), d disable, r rescan, q back", "  c 清除覆盖（预览默认值），d 禁用，r 重新扫描，q 返回"),
    HelpLineImport6 => ("  Import preview/results scroll: j/k PgUp/PgDn Home/End/g/G; preview read-only; confirm atomic.", "  导入预览/结果滚动：j/k PgUp/PgDn Home/End/g/G；预览只读；确认原子持久化。"),
    HelpLineImport7 => ("  Sensitive environment values are filtered by core; config.toml is shared with CLI/GUI.", "  敏感环境变量值由核心过滤；config.toml 与 CLI/GUI 共享。"),
    HelpLineShell => ("SHELL INTEGRATION", "Shell 集成"),
    HelpLineShell1 => ("  First run lists all four shells; Space selects, Enter previews, r rescans, q skips.", "  首次运行列出全部四个 Shell；Space 选择，Enter 预览，r 重新扫描，q 跳过。"),
    HelpLineShell2 => ("  A skip persists an empty shells.enabled; later starts show only a compact notice.", "  跳过会持久化空的 shells.enabled；后续启动只显示简要提示。"),
    HelpLineShell3 => ("  Startup notices: Enter repair, i ignore this session, d disable/dismiss (persisted),", "  启动通知：Enter 修复，i 本次忽略，d 禁用/忽略（持久化），"),
    HelpLineShell4 => ("  Esc close for this session. A reinstall at a different path may prompt once again.", "  Esc 本次关闭。在其他路径重新安装可能会再次提示。"),
    HelpLineShell5 => ("  Add/edit is blocked while a target shell is disabled or its loader is invalid:", "  目标 Shell 被禁用或其加载器无效时，新增/编辑会被阻止："),
    HelpLineShell6 => ("  the draft is kept and e/Enter opens the same enable/setup flow.", "  草稿会保留，按 e/Enter 打开相同的启用/设置流程。"),
    HelpLineShell7 => ("  Successful writes auto-sync affected shells when runtime.auto_sync is true;", "  当 runtime.auto_sync 为 true 时，成功写入会自动同步受影响的 Shell；"),
    HelpLineShell8 => ("  results show per-shell status, loader warnings and reload commands. Import syncs once.", "  结果显示每个 Shell 的状态、加载器警告和重载命令。导入只同步一次。"),
    HelpLineUninstall => ("UNINSTALL", "卸载"),
    HelpLineUninstall1 => ("  U: choose retain (default) or purge, review the read-only impact preview, then confirm", "  U：选择保留（默认）或清除，查看只读影响预览后确认"),
    HelpLineUninstall2 => ("  Purge needs a second explicit confirmation; target files, backups and config are never deleted", "  清除需要第二次显式确认；目标文件、备份和配置绝不会删除"),
    HelpLineTargetTypes => ("TARGET TYPES", "目标类型"),
    HelpLineStatusLayers => ("STATUS LAYERS", "状态层"),
    HelpLineStatus1 => ("  1 DB saved    2 generated file    3 loader installed    4 current shell unknown", "  1 DB 已保存    2 生成文件    3 加载器已安装    4 当前 Shell 未知"),
    HelpLineStatus2 => ("  Saving writes the database; with auto_sync on, affected shells sync automatically. Reload is never automatic.", "  保存会写入数据库；启用 auto_sync 时会自动同步受影响的 Shell。重载永远不会自动执行。"),
    HelpLineStatus3 => ("  Reloading the current terminal is always manual; the TUI never runs source/Invoke-Expression.", "  重载当前终端始终需要手动执行；TUI 从不运行 source/Invoke-Expression。"),
    HelpLineNotes => ("NOTES", "说明"),
    HelpLineNotes1 => ("  Sensitive environment values (PASSWORD/TOKEN/SECRET/API_KEY/APIKEY) are masked in details, previews and errors.", "  敏感环境变量值（PASSWORD/TOKEN/SECRET/API_KEY/APIKEY）在详情、预览和错误中都会隐藏。"),
    HelpLineNotes2 => ("  Preview replaces only sensitive environment values with *** before the core renderer sees them, matching CLI get/list/export.", "  预览在核心渲染器看到之前只将敏感环境变量值替换为 ***，与 CLI get/list/export 一致。"),
    HelpLineNotes3 => ("  Terminal smaller than 80x24 shows a clear message, ignores other keys, and clears modals; resize to continue.", "  终端小于 80x24 时显示明确提示，忽略其他按键并清除弹窗；调整大小后继续。"),
    HelpLineNotes4 => ("  No mouse, clipboard, Nerd Font or emoji dependency; ASCII fallback via ALIASMGR_TUI_ASCII=1.", "  不依赖鼠标、剪贴板、Nerd Font 或 emoji；通过 ALIASMGR_TUI_ASCII=1 启用 ASCII 回退。"),
    HelpLineNotes5 => ("  Ctrl+C quits (asks before discarding an unsaved editor draft).", "  Ctrl+C 退出（放弃未保存的编辑器草稿前会询问）。"),
    HelpLineNotes6 => ("  ! or m opens full recent warning/error messages (j/k PgUp/PgDn Home/End scroll); warnings/errors may use two status lines.", "  ! 或 m 打开最近警告/错误的完整消息（j/k PgUp/PgDn Home/End 滚动）；警告/错误状态最多占两行。"),
    HelpLineNotes7 => ("  ? opens Help from non-text screens (settings, import/export preview, uninstall, preview, doctor, results, shell setup, non-text editor fields); Esc returns to the same screen with its state kept. Editor text fields/list sub-inputs and other text inputs keep ? as a character; a saving editor keeps its own keys.", "  在非文本输入界面（设置、导入/导出预览、卸载、预览、诊断、结果、Shell 集成、编辑器非文本字段）按 ? 打开帮助；Esc 返回原界面并保留其状态。编辑器文本字段/列表子输入及其它文本输入中 ? 仍作为字符输入；保存期间的编辑器保留自身键位。"),
    HelpLineNotes8 => ("  Esc abandons a running read-only Import preview or Doctor scan; its late result is ignored. Write jobs (import confirm, export, sync, uninstall, saves) cannot be cancelled. Ctrl+C follows the quit ladder on every screen (confirm/wait with a draft or job, otherwise quit directly). q does the same only on screens whose footer/help binds q to quit; text inputs keep q as a character and Shell setup keeps q as skip/back.", "  导入预览或诊断扫描等只读后台任务运行中按 Esc 可放弃等待并离开当前屏，晚到结果会被忽略。写入任务（导入确认、导出、同步、卸载、保存等）不可取消。Ctrl+C 在所有界面按退出阶梯处理（存在草稿或后台任务时确认/等待，否则直接退出）。q 仅在键栏/帮助声明 q=退出的界面执行同样流程；文本输入中 q 仍为字符，Shell 集成面板中 q 仍为跳过/返回。"),
    HelpLineNotes9 => ("  TUI is an interactive full-screen terminal UI; for screen readers, linear output, scripts or automation use the CLI commands. TERM=dumb drops colour/Unicode borders but still uses alternate screen and raw mode; external termination (SIGTERM etc.) may not restore the terminal.", "  TUI 面向交互式全屏终端；屏幕阅读器、线性输出、脚本与自动化请使用 CLI 命令。TERM=dumb 仅降级颜色/Unicode 边框，仍使用 alternate screen 与 raw mode；外部强制终止（SIGTERM 等）不保证恢复终端。"),

    // ── Uninstall (R2.4) ─────────────────────────────────────────────
    UninstallTitleChoose => ("Uninstall — choose mode", "卸载 — 选择模式"),
    UninstallTitleConfirm => ("Uninstall — confirm", "卸载 — 确认"),
    UninstallTitleConfirmPurge => ("Uninstall — final purge confirmation", "卸载 — 最终清除确认"),
    UninstallTitleRunning => ("Uninstall — running", "卸载 — 执行中"),
    UninstallTitleResult => ("Uninstall — result", "卸载 — 结果"),
    UninstallLabelMode => ("Mode: ", "模式："),
    UninstallModeRetain => ("Retain (default)", "保留（默认）"),
    UninstallModePurge => ("Purge", "清除"),
    UninstallChooseHint => ("Impact preview is read-only. r = retain, p = purge, Enter = continue, Esc = cancel.", "影响预览只读。r = 保留，p = 清除，Enter = 继续，Esc = 取消。"),
    UninstallHeadingImpact => ("Impact preview (read-only):", "影响预览（只读）："),
    UninstallHeadingLoaders => ("Loader blocks:", "加载器区块："),
    UninstallNoLoaders => ("  (no loader candidate profiles)", "  （没有加载器候选配置文件）"),
    UninstallLoaderLine => ("  {}: {} — {}", "  {}：{} — {}"),
    UninstallLoaderBackup => ("    backup before rewrite: {} (keep {})", "    重写前备份：{}（保留 {} 份）"),
    UninstallLoaderMissing => ("no managed block", "没有受管区块"),
    UninstallLoaderPresent => ("managed block will be removed", "将移除受管区块"),
    UninstallLoaderShared => ("shared profile — managed block removed once", "共享配置文件 — 受管区块只移除一次"),
    UninstallLoaderUnsafe => ("blocked: malformed markers", "已阻止：标记格式错误"),
    UninstallLoaderUnreadable => ("blocked: profile unreadable", "已阻止：配置文件无法读取"),
    UninstallHeadingPurge => ("Files deleted by purge ({}):", "清除将删除的文件（{}）："),
    UninstallHeadingRetainedData => ("Retained data files ({}):", "保留的数据文件（{}）："),
    UninstallHeadingRetainedBackups => ("Retained backups:", "保留的备份："),
    UninstallRetainedBackupsEmpty => ("  (no backup directories found; existing backups are never deleted)", "  （未找到备份目录；现有备份永远不会被删除）"),
    UninstallRetainedConfig => ("Retained config: {}", "保留的配置：{}"),
    UninstallTargetsNeverDeleted => ("Referenced target files are never deleted or modified.", "被引用的目标文件绝不会被删除或修改。"),
    UninstallHeadingWarnings => ("Warnings:", "警告："),
    UninstallHeadingBlockers => ("Blocked — resolve these before uninstalling:", "已阻止 — 请先解决以下问题再卸载："),
    UninstallIssueShared => ("  ! shared profile ({}): one managed block is removed for every shell using {}", "  ! 共享配置文件（{}）：使用 {} 的所有 Shell 共用一个受管区块，只移除一次"),
    UninstallIssueUnsafe => ("  ! {} ({}): unpaired, duplicated or out-of-order markers; fix them by hand", "  ! {}（{}）：标记不成对、重复或顺序错误；请先手动修复"),
    UninstallIssueUnreadable => ("  ! {}: profile cannot be read ({})", "  ! {}：配置文件无法读取（{}）"),
    UninstallIssueConfig => ("  ! config.toml could not be parsed; defaults were used ({})", "  ! 无法解析 config.toml，已使用默认值（{}）"),
    UninstallIssueGeneric => ("  ! {}: {}", "  ! {}：{}"),
    UninstallConfirmHintRetain => ("Press y to confirm: only marked loader blocks are removed. Database (aliases.db and aliases.db.open.lock), generated files, journal, backups and config are kept.", "按 y 确认：只移除标记加载器区块。数据库（aliases.db 与 aliases.db.open.lock）、生成文件、journal、备份和配置都会保留。"),
    UninstallConfirmHintPurge => ("Press y to review the final purge confirmation. Purge also deletes generated files, aliases.db, aliases.db.open.lock and operation.journal; backups, config and targets are kept.", "按 y 查看最终清除确认。清除还会删除生成文件、aliases.db、aliases.db.open.lock 和 operation.journal；备份、配置和目标文件保留。"),
    UninstallConfirmPurgeHint => ("Final confirmation (!): purge permanently deletes generated files, aliases.db, aliases.db.open.lock and operation.journal. Backups, config and target files are never deleted. Press y again to purge, n/Esc to cancel.", "最终确认（!）：清除将永久删除生成文件、aliases.db、aliases.db.open.lock 和 operation.journal。备份、配置和目标文件绝不会删除。请再按 y 执行清除，n/Esc 取消。"),
    UninstallBlockedConfirm => ("Uninstall is blocked: resolve the profile blockers above first.", "卸载已被阻止：请先解决上述配置文件问题。"),
    UninstallRunningHint => ("Uninstall is running in the background...", "正在后台执行卸载..."),
    UninstallResultSuccess => ("Uninstall completed.", "卸载完成。"),
    UninstallResultWithErrors => ("Uninstall completed with {} error(s).", "卸载完成，但有 {} 个错误。"),
    UninstallHeadingRemovedLoaders => ("Removed loader blocks ({}):", "已移除的加载器区块（{}）："),
    UninstallHeadingBackups => ("Profile backups created ({}):", "已创建的配置备份（{}）："),
    UninstallHeadingRemovedFiles => ("Deleted files ({}):", "已删除的文件（{}）："),
    UninstallHeadingRetainedFiles => ("Retained files ({}):", "保留的文件（{}）："),
    UninstallHeadingErrors => ("Errors ({}):", "错误（{}）："),
    UninstallNone => ("  (none)", "  （无）"),
    UninstallResultBoundary => ("Target files, config.toml and backups were not deleted.", "目标文件、config.toml 和备份未被删除。"),
    UninstallResultFooter => ("Enter/Esc = back to Browse, q = quit", "Enter/Esc 返回浏览，q 退出"),
    UninstallResultPurgeNote => ("Note: returning to Browse creates a fresh empty database; press q here to leave the data purged.", "注意：返回浏览会创建新的空数据库；在此按 q 退出可保持数据已清除。"),
    UninstallFreshDatabase => ("A fresh empty database was created for this session.", "已为本次会话创建新的空数据库。"),
    UninstallRunningStatus => ("Uninstalling in the background...", "正在后台卸载..."),
    UninstallBlockedStatus => ("Uninstall blocked: fix the profile issues first.", "卸载已阻止：请先修复配置文件问题。"),
    UninstallWorkerFailed => ("Uninstall worker failed to start.", "卸载后台任务启动失败。"),
    UninstallJobFailed => ("Uninstall failed: {}", "卸载失败：{}"),
    UninstallCompletedStatus => ("Uninstall completed ({} loader block(s) removed, {} file(s) deleted).", "卸载完成（移除 {} 个加载器区块，删除 {} 个文件）。"),
    UninstallCompletedWithErrorsStatus => ("Uninstall completed with {} error(s).", "卸载完成，但有 {} 个错误。"),
    FooterUninstallBusyNote => ("uninstall in progress...", "正在卸载..."),

    // ── Shell setup screen (shared first-run / repair / preflight / doctor) ──
    PreflightShellDisabled => ("{} integration is not enabled", "{} 集成尚未启用"),
    PreflightLoaderMissing => ("{} loader block is not installed at {}", "{} 加载器块未安装在 {}"),
    PreflightLoaderInvalid => ("{} loader cannot be verified ({}: {})", "{} 加载器无法验证（{}：{}）"),
    SetupLoaderStatusInstalled => ("installed", "已安装"),
    SetupLoaderStatusMissing => ("missing", "缺失"),
    SetupLoaderStatusUnavailable => ("unavailable", "不可用"),
    SetupLoaderStatusError => ("error", "错误"),
    SetupDetecting => ("Detecting shells... version probes may take a moment.", "正在检测 Shell... 版本探测可能需要片刻。"),
    SetupDetectedProgress => ("Detected {}/4 shells; version probes may still be running.", "已检测 {}/4 个 Shell；版本探测可能仍在运行。"),
    SetupReadyKeys => ("Space selects, Enter previews, r rescans, q quits.", "Space 选择，Enter 预览，r 重新扫描，q 退出。"),
    SetupDetectionStopped => ("Detection stopped after {} shells; press r to rescan.", "检测在 {} 个 Shell 后停止；按 r 重新扫描。"),
    SetupWslPathStatus => ("WSL launcher detected. Enter a native Windows executable (for example Git Bash) and an absolute profile/RC path, or Esc and run doctor inside the distribution.", "检测到 WSL 启动器。请输入原生 Windows 可执行文件（例如 Git Bash）和绝对配置文件/RC 路径，或按 Esc 并在该发行版内运行 doctor。"),
    SetupPathStatus => ("Enter an absolute executable path, then a profile/RC path. Leading ~/ expands. Esc cancels.", "请输入绝对可执行文件路径，然后输入配置文件/RC 路径。开头的 ~/ 会展开。按 Esc 取消。"),
    SetupSelectAtLeastOne => ("Select at least one shell first.", "请先至少选择一个 Shell。"),
    SetupNoPlan => ("{}: no setup plan", "{}：没有设置计划"),
    SetupWslChooseNative => ("{} is the WSL launcher; press Enter to enter a native Windows executable, or run doctor inside WSL.", "{} 是 WSL 启动器；按 Enter 输入原生 Windows 可执行文件，或在 WSL 内运行 doctor。"),
    SetupNeedsExistingExe => ("{} still needs an executable that exists; press Enter on it and supply the paths.", "{} 仍需要一个存在的可执行文件；请按 Enter 并提供路径。"),
    SetupNeedsPathsFirst => ("{} still needs an executable and profile path; press Enter on it first.", "{} 仍需要可执行文件和配置文件路径；请先按 Enter 提供。"),
    SetupNoProfileTarget => ("{} has no usable profile target; enter a path first.", "{} 没有可用的配置文件目标；请先输入路径。"),
    SetupShellError => ("{}: {}", "{}：{}"),
    SetupReviewConfirm => ("Review every target and block. y applies exactly these, n cancels.", "请检查每个目标和区块。y 应用这些内容，n 取消。"),
    SetupExecutableMustBeAbsolute => ("Executable path must be absolute; use ~/... to expand the home directory (got {}).", "可执行文件路径必须是绝对路径；使用 ~/... 展开主目录（收到 {}）。"),
    SetupExecutableNotFound => ("Executable not found: {}", "未找到可执行文件：{}"),
    SetupProfileMustBeAbsolute => ("Profile/RC path must be absolute; use ~/... to expand the home directory (got {}).", "配置文件/RC 路径必须是绝对路径；使用 ~/... 展开主目录（收到 {}）。"),
    SetupExecutableNotDetected => ("{} executable was not detected.", "未检测到 {} 可执行文件。"),
    SetupResultEnabled => ("enabled", "已启用"),
    SetupLoaderInstalledWord => ("loader installed", "加载器已安装"),
    SetupLoaderPresentWord => ("loader already present", "加载器已存在"),
    SetupLoaderErrorWord => ("loader error: {}", "加载器错误：{}"),
    SetupSyncErrorWord => ("sync error: {}", "同步错误：{}"),
    SetupSyncFailedWord => ("sync failed: {}", "同步失败：{}"),
    SetupSyncOkWord => ("sync ok", "同步成功"),
    SetupReloadLine => ("Reload: {}", "重载：{}"),
    SetupShellLine => ("{}: {}", "{}：{}"),
    SetupListSeparator => (", ", "，"),
    SetupNoChanges => ("No changes.", "没有更改。"),
    SetupWslCannotDisable => ("WSL launcher rows cannot be disabled from Windows.", "无法从 Windows 禁用 WSL 启动器行。"),
    SetupDisabledNote => ("{} disabled; its loader block is left in place until removed with the CLI shell uninstall command.", "{} 已禁用；其加载块会保留，直到使用 CLI shell uninstall 命令移除。"),
    SetupWslCannotOverride => ("WSL launcher rows cannot use Windows executable/profile overrides.", "WSL 启动器行不能使用 Windows 可执行文件/配置文件覆盖。"),
    SetupOverridesCleared => ("{}: executable/profile overrides will be cleared and platform defaults used. Enter previews; nothing is written yet.", "{}：可执行文件/配置文件覆盖将被清除并改用平台默认值。按 Enter 预览；尚未写入任何内容。"),
    SetupWslLauncherHint => ("WSL launcher: press Enter to enter a native Windows executable, or run doctor inside the distribution.", "WSL 启动器：按 Enter 输入原生 Windows 可执行文件，或在该发行版内运行 doctor。"),
    SetupStillDetecting => ("Still detecting; wait for the rows to appear.", "仍在检测；请等待列表出现。"),
    SetupNeedsPathChoiceHint => ("Choose 1 (install and restart), 2 (enter paths), or 3 (cancel).", "选择 1（安装并重启）、2（输入路径）或 3（取消）。"),
    SetupInstallInstruction => ("Install {} and add it to PATH, then restart aliasmgr and run doctor again.", "安装 {} 并将其加入 PATH，然后重启 aliasmgr 并再次运行 doctor。"),
    SetupCancelled => ("Cancelled.", "已取消。"),
    SetupSomeFailed => ("Some shells failed; fix the path or retry, or q to return.", "部分 Shell 失败；请修复路径或重试，或按 q 返回。"),
    SetupTitleFirstRun => ("Alias Manager — Shell integration (first run)", "Alias Manager — Shell 集成（首次运行）"),
    SetupTitleRepair => ("Alias Manager — Shell integration (repair)", "Alias Manager — Shell 集成（修复）"),
    SetupTitlePreflight => ("Alias Manager — Shell integration (required by this alias)", "Alias Manager — Shell 集成（此别名需要）"),
    SetupTitleSettings => ("Alias Manager — Shell integration settings", "Alias Manager — Shell 集成设置"),
    SetupTitleDoctorDetecting => ("Alias Manager — Shell integration (detecting...)", "Alias Manager — Shell 集成（检测中...）"),
    SetupTitleDoctor => ("Alias Manager — Shell integration", "Alias Manager — Shell 集成"),
    SetupWslRowDetail => ("WSL launcher (Enter: enter a native Windows path)", "WSL 启动器（Enter：输入原生 Windows 路径）"),
    SetupUnknownPath => ("<unknown>", "<未知>"),
    SetupVersionSuffix => (" v{}", " v{}"),
    SetupNotFoundRow => ("not found [{}]", "未找到 [{}]"),
    SetupPlatformUnavailableRow => ("not available on this OS", "此操作系统不可用"),
    SetupLoaderTarget => ("    loader: {}", "    加载器：{}"),
    SetupShellsTitle => ("Shells", "Shell"),
    SetupListTitle => ("{} [{}/{}]", "{} [{}/{}]"),
    SetupOptionInstall => ("install instructions", "安装说明"),
    SetupOptionManual => ("enter paths", "输入路径"),
    SetupKeysTitle => ("Keys", "按键"),
    SetupPathsTitle => ("Paths", "路径"),
    SetupOptionsTitle => ("Options", "选项"),
    SetupPreviewTitle => ("Preview", "预览"),
    SetupResultTitle => ("Result", "结果"),
    SetupStatusTitle => ("Status", "状态"),
    SetupPathInputBody => ("{} is not ready. Enter an absolute executable and profile/RC path.\n{} Executable: {}\n{} Profile/RC: {}\n\nLeading ~/ (or ~\\) expands to the home directory. Tab switches fields, Enter accepts, Esc cancels.", "{} 尚未就绪。请输入绝对可执行文件路径和配置文件/RC 路径。\n{} 可执行文件：{}\n{} 配置文件/RC：{}\n\n开头的 ~/（或 ~\\）会展开为主目录。Tab 切换字段，Enter 接受，Esc 取消。"),
    SetupPathInputBodyEmbedded => ("{} is not ready. Enter an absolute executable and profile/RC path.\n{} Executable: {}\n{} Profile/RC: {}", "{} 尚未就绪。请输入绝对可执行文件路径和配置文件/RC 路径。\n{} 可执行文件：{}\n{} 配置文件/RC：{}"),
    SetupNeedsPathBody => ("{} was not detected.\n\n1) Install {} and add it to PATH, then restart aliasmgr and run doctor again.\n2) It is installed in a non-standard location: enter the executable and profile/RC paths.\n3) Cancel without enabling this shell.", "未检测到 {}。\n\n1) 安装 {} 并将其加入 PATH，然后重启 aliasmgr 并再次运行 doctor。\n2) 它安装在非标准位置：请输入可执行文件和配置文件/RC 路径。\n3) 取消且不启用此 Shell。"),
    SetupConfirmHeading => ("{} — {}\n{}\n\n", "{} — {}\n{}\n\n"),
    SetupConfirmKeys => ("Up/Down scroll   y = apply this exact set   n = cancel", "Up/Down 滚动   y = 应用这组内容   n = 取消"),
    SetupResultDoctorFooter => ("PgUp/PgDn/Home/End scroll; Enter rescans, q/Esc quits.", "PgUp/PgDn/Home/End 滚动；Enter 重新扫描，q/Esc 退出。"),
    SetupResultFooter => ("PgUp/PgDn/Home/End scroll; Enter/Esc returns; the result above is kept.", "PgUp/PgDn/Home/End 滚动；Enter/Esc 返回；上面的结果会保留。"),
    SetupResultFailureFooter => ("PgUp/PgDn/Home/End scroll; Enter retries, q/Esc closes.", "PgUp/PgDn/Home/End 滚动；Enter 重试，q/Esc 关闭。"),
    SetupResultStatusSummary => ("Shell integration result; press m for the full summary.", "Shell 集成结果；按 m 查看完整摘要。"),
    SetupDoctorNoChanges => ("doctor: no changes", "doctor: 无变更"),

    // ── R2.2 per-shell loader actions (install/repair/remove) ─────────
    SetupLoaderActionTitle => ("Loader operation", "加载器操作"),
    SetupLoaderActionInstall => ("install/repair loader", "安装/修复加载器"),
    SetupLoaderActionUninstall => ("remove loader", "移除加载器"),
    SetupLoaderActionHeading => ("{} — {}\nTarget: {}\nCurrent loader: {}\nProfile change: {}\nEnabled intent: {}\nBackup: {}\n", "{} — {}\n目标：{}\n当前加载器：{}\n配置文件更改：{}\n启用意图：{}\n备份：{}\n"),
    SetupLoaderActionShared => ("Shared profile: also used by {}. One loader block can source only one generated file.\n", "共享配置文件：{} 也使用该路径。一个加载块只能加载一个生成文件。\n"),
    SetupLoaderActionCurrentBlock => ("Current managed block (will be removed or replaced):", "当前受管区块（将被移除或替换）："),
    SetupLoaderActionBlockTitle => ("Managed block to write:", "将写入的受管区块："),
    SetupLoaderActionDataUntouched => ("The alias database, generated files and target files are not deleted or modified; only the marked block and enabled intent change.", "别名数据库、生成文件和目标文件不会被删除或修改；只会更改标记块和启用意图。"),
    SetupLoaderActionConfirmKeys => ("Up/Down scroll   y = confirm   n/Esc = cancel", "Up/Down 滚动   y = 确认   n/Esc = 取消"),
    SetupLoaderActionReview => ("Review the loader operation. y applies it, n/Esc cancels.", "请检查加载器操作。按 y 应用，n/Esc 取消。"),
    SetupLoaderActionTargetNone => ("<no profile target>", "<无配置文件目标>"),
    SetupLoaderActionBlockedWsl => ("WSL bash is integrated inside the Linux distribution. Run aliasmgr doctor there; Alias Manager will not write a Windows profile for it.", "WSL bash 需在 Linux 发行版内集成。请在该发行版内运行 aliasmgr doctor；Alias Manager 不会为其写入 Windows 配置文件。"),
    SetupLoaderActionBlockedUnavailable => ("{} has no profile/RC target on this platform; set a profile path first.", "{} 在当前平台上没有配置文件/RC 目标；请先设置配置文件路径。"),
    SetupLoaderActionBlockedUnsafe => ("The profile has unpaired, duplicated or out-of-order Alias Manager markers; fix them by hand before repairing or removing the loader.", "配置文件中的 Alias Manager 标记不成对、重复或顺序错误；请先手动修复，再修复或移除加载器。"),
    SetupLoaderActionBlockedUnreadable => ("The profile cannot be read ({}: {}).", "无法读取配置文件（{}：{}）。"),
    SetupLoaderActionBlockedConfig => ("The configuration is invalid: {}", "配置无效：{}"),
    SetupLoaderActionBlockedGeneric => ("{} cannot apply this loader operation ({}).", "{} 无法执行此加载器操作（{}）。"),
    SetupLoaderStateMissing => ("missing (no managed block)", "缺失（没有受管区块）"),
    SetupLoaderStateValid => ("valid (expected block at the end)", "有效（预期区块位于末尾）"),
    SetupLoaderStateStale => ("stale (hand-edited or relocated block)", "过期（区块被手动修改或位置移动）"),
    SetupLoaderStateOtherRoot => ("points to another config root", "指向另一个配置根"),
    SetupLoaderStateUnreadable => ("unreadable profile", "配置文件无法读取"),
    SetupLoaderStateUnsafe => ("unsafe markers", "标记不安全"),
    SetupLoaderStateUnavailable => ("no profile target", "没有配置文件目标"),
    SetupLoaderStateError => ("configuration or target error", "配置或目标错误"),
    SetupLoaderChangeNone => ("the profile is not rewritten", "不会重写配置文件"),
    SetupLoaderChangeWrite => ("write the marked loader block", "写入带标记的加载块"),
    SetupLoaderChangeReplace => ("replace or relocate the existing marked block", "替换现有标记块或将其移到末尾"),
    SetupLoaderChangeRemove => ("remove the marked loader block; other profile content is kept", "移除带标记的加载块；保留配置文件中的其他内容"),
    SetupLoaderWillEnable => ("enable {} after the loader is written", "写入加载器后启用 {}"),
    SetupLoaderWillDisable => ("disable {} after the loader is removed", "移除加载器后禁用 {}"),
    SetupLoaderIntentUnchanged => ("no change", "无变化"),
    SetupLoaderBackupCreate => ("existing profile backed up to {} (retain {})", "现有配置文件备份到 {}（保留 {} 份）"),
    SetupLoaderBackupNone => ("the profile is not rewritten, so no backup is created", "不会重写配置文件，因此不创建备份"),
    SetupLoaderResultWritten => ("loader written", "加载器已写入"),
    SetupLoaderResultReplaced => ("loader replaced", "加载器已替换"),
    SetupLoaderResultRemoved => ("loader removed", "加载器已移除"),
    SetupLoaderResultUnchanged => ("loader unchanged", "加载器未变化"),
    SetupLoaderResultDisabled => ("disabled", "已禁用"),
    SetupLoaderResultEnabledUnchanged => ("enabled (unchanged)", "已启用（未变化）"),
    SetupLoaderResultDisabledUnchanged => ("disabled (unchanged)", "已禁用（未变化）"),
    SetupLoaderResultBackup => ("backup kept in {}", "备份保留于 {}"),
}

/// Reads `runtime.language` permissively from the shared config root before
/// terminal setup (for example non-TTY startup errors), defaulting to English.
pub fn language_for_root(root: &std::path::Path) -> Language {
    aliasmgr_core::config::AppPaths {
        root: root.to_path_buf(),
    }
    .load_config()
    .map(|config| Language::from_config_value(&config.runtime.language))
    .unwrap_or(Language::En)
}

/// Replaces positional `{}` placeholders in order. Missing arguments leave the
/// placeholder visible instead of panicking.
pub fn fill(template: &str, args: &[String]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut rest = template;
    let mut index = 0usize;
    while let Some(position) = rest.find("{}") {
        result.push_str(&rest[..position]);
        if let Some(argument) = args.get(index) {
            result.push_str(argument);
            index += 1;
        } else {
            result.push_str("{}");
        }
        rest = &rest[position + 2..];
    }
    result.push_str(rest);
    result
}

pub fn text(language: Language, key: Key) -> &'static str {
    key.text(language)
}

pub fn format(language: Language, key: Key, args: &[String]) -> String {
    fill(key.text(language), args)
}

/// Localized label for an automatic-sync reason code (`"save"`, `"delete"`, …).
pub fn reason_label(language: Language, reason: &str) -> String {
    let key = match reason {
        "save" => Some(Key::ReasonSave),
        "delete" => Some(Key::ReasonDelete),
        "rename" => Some(Key::ReasonRename),
        "enable" => Some(Key::ReasonEnable),
        "disable" => Some(Key::ReasonDisable),
        "import" => Some(Key::ReasonImport),
        "bulk_enable" => Some(Key::ReasonBulkEnable),
        "bulk_disable" => Some(Key::ReasonBulkDisable),
        "bulk_delete" => Some(Key::ReasonBulkDelete),
        "bulk_add_tag" => Some(Key::ReasonBulkAddTag),
        "bulk_remove_tag" => Some(Key::ReasonBulkRemoveTag),
        _ => None,
    };
    match key {
        Some(key) => key.text(language).to_string(),
        None => reason.to_string(),
    }
}

/// Stable doctor codes get a TUI-owned message so an English TUI never shows
/// the Chinese core defaults; unknown codes fall back to the core text.
pub fn doctor_message(language: Language, finding: &DoctorFinding) -> String {
    let key = match finding.code {
        "database_missing" => Key::DoctorDatabaseMissingMessage,
        "generated_missing" => Key::DoctorGeneratedMissingMessage,
        "generated_unreadable" => Key::DoctorGeneratedUnreadableMessage,
        "generated_modified" => Key::DoctorGeneratedModifiedMessage,
        "sync_failed" => Key::DoctorSyncFailedMessage,
        "loader_missing" => Key::DoctorLoaderMissingMessage,
        "loader_unsupported" => Key::DoctorLoaderUnsupportedMessage,
        "stale" => Key::DoctorStaleMessage,
        "unreliable_filesystem" => Key::DoctorUnreliableFilesystemMessage,
        "render_failed" => Key::DoctorRenderFailedMessage,
        "loader_unreadable" => Key::DoctorLoaderUnreadableMessage,
        "loader_permission" => Key::DoctorLoaderPermissionMessage,
        "loader_io" => Key::DoctorLoaderIoMessage,
        "loader_unsafe" => Key::DoctorLoaderUnsafeMessage,
        "config_invalid" => Key::DoctorConfigInvalidMessage,
        "loader_shared_path" => Key::DoctorLoaderSharedPathMessage,
        "executable_override_missing" => Key::DoctorExecutableOverrideMissingMessage,
        "executable_override_not_executable" => Key::DoctorExecutableOverrideNotExecutableMessage,
        "legacy_loader_block" => Key::DoctorLegacyLoaderBlockMessage,
        _ => return finding.message.clone(),
    };
    key.text(language).to_string()
}

/// Localized preflight problem text. English preserves the core message
/// verbatim; Chinese is derived from the stable code and the metadata core
/// exposes so the dialog and status line never mix languages.
pub fn readiness_problem_message(language: Language, problem: &ShellReadinessProblem) -> String {
    if language == Language::En {
        return problem.message.clone();
    }
    match problem.code {
        "shell_disabled" => format(
            language,
            Key::PreflightShellDisabled,
            &[problem.kind.label().to_string()],
        ),
        "loader_missing" => format(
            language,
            Key::PreflightLoaderMissing,
            &[
                problem.kind.label().to_string(),
                problem
                    .loader_target
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
            ],
        ),
        code => {
            let prefix = format!(
                "{} loader cannot be verified ({code}: ",
                problem.kind.label()
            );
            let detail = if problem.message.starts_with(&prefix) && problem.message.ends_with(')') {
                &problem.message[prefix.len()..problem.message.len() - 1]
            } else {
                problem.message.as_str()
            };
            format(
                language,
                Key::PreflightLoaderInvalid,
                &[
                    problem.kind.label().to_string(),
                    code.to_string(),
                    detail.to_string(),
                ],
            )
        }
    }
}

pub fn doctor_action(language: Language, finding: &DoctorFinding) -> Option<String> {
    let core_action = finding.action.as_ref()?;
    if finding.code == "stale" {
        // Cross-crate contract: core pins its two stale remedies as
        // STALE_ACTION_SYNC / STALE_ACTION_MANUAL. Match both explicitly and
        // fall back to the raw core text if a future remedy is added.
        let key = match core_action.as_str() {
            STALE_ACTION_SYNC => Key::DoctorStaleActionSync,
            STALE_ACTION_MANUAL => Key::DoctorStaleActionManual,
            other => return Some(other.to_string()),
        };
        return Some(key.text(language).to_string());
    }
    let key = match finding.code {
        "database_missing" => Some(Key::DoctorDatabaseMissingAction),
        "loader_missing" => Some(Key::DoctorLoaderMissingAction),
        "unreliable_filesystem" => Some(Key::DoctorUnreliableFilesystemAction),
        "loader_unreadable" => Some(Key::DoctorLoaderUnreadableAction),
        "loader_permission" => Some(Key::DoctorLoaderPermissionAction),
        "loader_io" => Some(Key::DoctorLoaderIoAction),
        "loader_unsafe" => Some(Key::DoctorLoaderUnsafeAction),
        "config_invalid" => Some(Key::DoctorConfigInvalidAction),
        "loader_shared_path" => Some(Key::DoctorLoaderSharedPathAction),
        "loader_unsupported" => Some(Key::DoctorLoaderUnsupportedAction),
        "executable_override_missing" => Some(Key::DoctorExecutableOverrideMissingAction),
        "executable_override_not_executable" => {
            Some(Key::DoctorExecutableOverrideNotExecutableAction)
        }
        "legacy_loader_block" => Some(Key::DoctorLegacyLoaderBlockAction),
        _ => None,
    };
    match key {
        Some(key) => Some(key.text(language).to_string()),
        None => Some(core_action.clone()),
    }
}

#[macro_export]
macro_rules! tr {
    ($language:expr, $key:path) => {
        $crate::i18n::text($language, $key)
    };
    ($language:expr, $key:path, $($argument:expr),+ $(,)?) => {{
        let arguments = [$(($argument).to_string()),+];
        $crate::i18n::format($language, $key, &arguments)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    use aliasmgr_core::{
        doctor::DoctorFinding,
        model::{ShellKind, TargetType},
    };

    #[test]
    fn both_language_packs_define_every_key_and_stay_non_empty() {
        assert!(
            Key::ALL.len() > 300,
            "the TUI pack should cover every screen"
        );
        for key in Key::ALL {
            let en = key.text(Language::En);
            let zh = key.text(Language::Zh);
            if *key == Key::FilterSummarySeparator {
                assert_eq!(en, "  ");
                assert_eq!(zh, "  ");
                continue;
            }
            assert!(!en.trim().is_empty(), "empty en for {key:?}");
            assert!(!zh.trim().is_empty(), "empty zh for {key:?}");
        }
    }

    #[test]
    fn language_codes_normalize_unknown_values_to_english() {
        assert_eq!(Language::from_config_value("en"), Language::En);
        assert_eq!(Language::from_config_value("zh"), Language::Zh);
        assert_eq!(Language::from_config_value(" zh "), Language::Zh);
        assert_eq!(Language::from_config_value("fr"), Language::En);
        assert_eq!(Language::from_config_value(""), Language::En);
        assert_eq!(Language::En.code(), "en");
        assert_eq!(Language::Zh.code(), "zh");
        assert_eq!(Language::En.other(), Language::Zh);
        assert_eq!(Language::Zh.other(), Language::En);
    }

    #[test]
    fn positional_formatting_preserves_missing_and_literal_braces() {
        let template = "{} and {} plus {{args}} and {{{{args}}}}";
        assert_eq!(
            fill(template, &["one".to_string(), "two".to_string()]),
            "one and two plus {{args}} and {{{{args}}}}"
        );
        assert_eq!(fill("{} {}", &["one".to_string()]), "one {}");
        assert_eq!(
            format(
                Language::Zh,
                Key::RowsRange,
                &["1".into(), "2".into(), "3".into()]
            ),
            "行 1-2/3"
        );
    }

    #[test]
    fn doctor_codes_are_localized_in_both_languages_with_core_fallback() {
        let finding = |code: &'static str, message: &str, action: Option<&str>| DoctorFinding {
            shell: Some(ShellKind::Bash),
            severity: "warning",
            code,
            message: message.to_string(),
            action: action.map(str::to_string),
            detail: None,
        };
        let missing = finding(
            "loader_missing",
            "Shell Bash 加载块未安装",
            Some("重新安装 Shell 集成"),
        );
        assert_eq!(
            doctor_message(Language::En, &missing),
            "The Alias Manager loader is not installed in this shell profile."
        );
        assert_eq!(
            doctor_message(Language::Zh, &missing),
            "此 Shell 配置文件中未安装 Alias Manager 加载器。"
        );
        assert_eq!(
            doctor_action(Language::En, &missing).as_deref(),
            Some("Reinstall shell integration.")
        );
        assert_eq!(
            doctor_action(Language::Zh, &missing).as_deref(),
            Some("重新安装 Shell 集成。")
        );
        assert!(!doctor_message(Language::En, &missing).contains('加'));

        let unsupported = finding(
            "loader_unsupported",
            "Shell Bash 未安装，此平台上没有可用的 profile 目标",
            Some("在此平台安装该 Shell，或在 Shell 集成设置中禁用该 Shell"),
        );
        assert_eq!(
            doctor_message(Language::En, &unsupported),
            "This shell is enabled but not installed on this platform, so no profile target is available for a loader."
        );
        assert!(doctor_message(Language::Zh, &unsupported).contains("未在当前平台安装"));
        assert_eq!(
            doctor_action(Language::En, &unsupported).as_deref(),
            Some(
                "Install this shell on this platform, or disable it in Shell integration settings."
            )
        );
        assert!(doctor_action(Language::Zh, &unsupported)
            .unwrap()
            .contains("禁用该 Shell"));

        let stale_sync = finding("stale", "Shell Bash 生成文件过期", Some("执行同步"));
        assert_eq!(
            doctor_action(Language::En, &stale_sync).as_deref(),
            Some("Run a sync for this shell.")
        );
        let stale_manual = finding(
            "stale",
            "Shell Bash 生成文件过期",
            Some("该 Shell 已无别名；请手动删除对应生成文件，或创建别名后重新同步"),
        );
        assert!(doctor_action(Language::En, &stale_manual)
            .unwrap()
            .contains("remove its generated file manually"));

        let legacy_block = finding(
            "legacy_loader_block",
            "在清除或更改路径覆盖前记录过的 Profile 路径中仍存在 Alias Manager 标记块。",
            Some("运行 aliasmgr uninstall（或 GUI 设置 → 危险区域 → 卸载）清理旧位置的标记块。"),
        );
        assert_eq!(
            doctor_action(Language::En, &legacy_block).as_deref(),
            Some(Key::DoctorLegacyLoaderBlockAction.text(Language::En))
        );
        let legacy_en = doctor_action(Language::En, &legacy_block).unwrap();
        assert!(
            legacy_en.contains("GUI Settings > Danger zone > Uninstall"),
            "{legacy_en}"
        );
        assert!(legacy_en.contains("aliasmgr uninstall"), "{legacy_en}");
        let legacy_zh = doctor_action(Language::Zh, &legacy_block).unwrap();
        assert!(
            legacy_zh.contains("GUI 设置 → 危险区域 → 卸载"),
            "{legacy_zh}"
        );
        assert_eq!(
            doctor_message(Language::En, &legacy_block),
            "An Alias Manager marker block still exists in a profile path recorded before an override was cleared or changed."
        );

        let unknown = finding("brand_new_code", "核心原始消息", Some("核心操作"));
        assert_eq!(doctor_message(Language::En, &unknown), "核心原始消息");
        assert_eq!(
            doctor_action(Language::En, &unknown).as_deref(),
            Some("核心操作")
        );
    }

    #[test]
    fn zh_pack_translates_key_screens() {
        assert_eq!(Language::Zh.text(Key::ScreenDoctor), "诊断");
        assert_eq!(Language::Zh.text(Key::FieldName), "名称");
        assert_eq!(Language::Zh.text(Key::ModalConfirmDeleteTitle), "删除别名");
        assert_eq!(Language::Zh.text(Key::KeyDeleteDestructive), "删除 (!)");
        assert_eq!(Language::Zh.text(Key::StrategyOverwrite), "覆盖");
        assert_eq!(
            Language::En.text(Key::TargetTypePythonScript),
            "python_script"
        );
        assert_eq!(
            Language::Zh.text(Key::TargetTypePythonScript),
            "Python 脚本"
        );
        assert_eq!(
            Language::Zh.text(Key::TargetTypeChangeDirectory),
            "切换目录"
        );
        assert_eq!(
            reason_label(Language::Zh, "save"),
            "保存",
            "auto-sync reasons are localized at display time"
        );
        assert_eq!(reason_label(Language::En, "custom"), "custom");
        assert_eq!(
            Language::Zh.text(Key::SemanticsBatch),
            "通过批处理执行器运行；会拒绝 % ! & | ^ < >"
        );
        // Keep the target-type helper mapping driven by the same keys.
        let _ = TargetType::NativeExecutable;
    }

    #[test]
    fn every_known_doctor_code_localizes_to_english_without_chinese_core_text() {
        let codes = [
            "database_missing",
            "generated_missing",
            "generated_unreadable",
            "generated_modified",
            "sync_failed",
            "loader_missing",
            "stale",
            "unreliable_filesystem",
            "render_failed",
            "loader_unreadable",
            "loader_permission",
            "loader_io",
            "loader_unsafe",
            "config_invalid",
            "loader_shared_path",
            "loader_unsupported",
            "executable_override_missing",
            "executable_override_not_executable",
            "legacy_loader_block",
        ];
        assert_eq!(codes.len(), 19);
        let has_cjk = |value: &str| {
            value
                .chars()
                .any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character))
        };
        for code in codes {
            let action = if matches!(
                code,
                "generated_missing"
                    | "generated_unreadable"
                    | "generated_modified"
                    | "sync_failed"
                    | "render_failed"
                    | "loader_shared_path"
                    | "loader_unsupported"
            ) {
                None
            } else if code == "stale" {
                Some("执行同步".to_string())
            } else {
                Some("核心操作".to_string())
            };
            let finding = DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code,
                message: "核心消息".into(),
                action,
                detail: None,
            };
            let english = doctor_message(Language::En, &finding);
            assert!(!english.contains("核心消息"), "{code}: {english}");
            assert!(!has_cjk(&english), "{code}: {english}");
            if let Some(english_action) = doctor_action(Language::En, &finding) {
                assert!(
                    !english_action.contains("核心操作"),
                    "{code}: {english_action}"
                );
                assert!(!has_cjk(&english_action), "{code}: {english_action}");
            }

            // Chinese mode uses the TUI table too, not the core fallback.
            let chinese = doctor_message(Language::Zh, &finding);
            assert_ne!(chinese, "核心消息", "{code}");
            assert!(has_cjk(&chinese), "{code}: {chinese}");
            if let Some(chinese_action) = doctor_action(Language::Zh, &finding) {
                assert_ne!(chinese_action, "核心操作", "{code}");
                assert!(has_cjk(&chinese_action), "{code}: {chinese_action}");
            }
        }
        let manual_stale = DoctorFinding {
            shell: Some(ShellKind::Bash),
            severity: "warning",
            code: "stale",
            message: "Shell Bash 生成文件过期".into(),
            action: Some(STALE_ACTION_MANUAL.into()),
            detail: None,
        };
        assert!(doctor_action(Language::En, &manual_stale)
            .unwrap()
            .contains("remove its generated file manually"));
        assert!(doctor_action(Language::Zh, &manual_stale)
            .unwrap()
            .contains("手动删除对应生成文件"));
        let unknown_stale = DoctorFinding {
            shell: Some(ShellKind::Bash),
            severity: "warning",
            code: "stale",
            message: "Shell Bash 生成文件过期".into(),
            action: Some("未来新增的 core 操作".into()),
            detail: None,
        };
        assert_eq!(
            doctor_action(Language::En, &unknown_stale).as_deref(),
            Some("未来新增的 core 操作")
        );
        assert_eq!(STALE_ACTION_SYNC, "执行同步");
    }

    #[test]
    fn language_for_root_reads_shared_config_permissively() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-tui-i18n-root-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(language_for_root(&root), Language::En);
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.runtime.language = "zh".into();
        config.save(&paths).unwrap();
        assert_eq!(language_for_root(&root), Language::Zh);
        std::fs::write(paths.config_file(), "not = [valid").unwrap();
        assert_eq!(language_for_root(&root), Language::En);
        let _ = std::fs::remove_dir_all(root);
    }
}
