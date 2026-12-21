# ARCHITECTURE.md — Alias Manager 架构与开发参考

本文件供需要了解或修改项目代码的开发者/agent 按需阅读，包含架构、模块职责、数据流与关键不变量。
通用的 agent 协作、开发、审查、测试与发布规则见 `AGENTS.md`；面向用户的文档是 `README.md` 与 `docs/user-guide.md`。

## 1. 项目概览

- Rust workspace，目标平台 Linux 与 Windows。
- 支持 Shell：Bash、Zsh、PowerShell 5.1、PowerShell 7。
- 三个前端：CLI（`aliasmgr-cli`）、TUI（`aliasmgr-cli` 的 `tui` feature / `aliasmgr-tui` crate）、GUI（Tauri 2，独立 workspace）。
- 单一事实来源：`<config-root>/aliases.db`（SQLite，bundled SQLite 3.54.1）。生成文件 `<config-root>/generated/*` 是可重建派生文件；各 Shell RC/Profile 只写入一个带标记的 loader 块。
- 普通执行路径使用结构化 argv；不执行整行字符串求值；`RawShellCommand`/高级 Shell 模式被校验拒绝。
- 默认语言 `en`（可切换 `zh`），共享 `runtime.language`。

## 2. 仓库布局

```text
crates/
  aliasmgr-core/        # 领域模型、存储、校验、执行器、Shell 适配器、同步、迁移、导入导出、诊断、卸载、检测、Shell 集成
  aliasmgr-cli/         # clap CLI + 可选 TUI feature；lib + bin（aliasmgr）
  aliasmgr-tui/         # ratatui + crossterm 终端 UI（默认由 CLI feature 引入）
  aliasmgr-gui/         # Tauri 2 GUI（src-tauri 独立 workspace）+ ui（React/Vite）
  aliasmgr-tests/       # 跨 Shell/锁/基准集成测试
scripts/                # CI/发布用验证脚本（verify-*.sh/.ps1），被 workflow 与 prerelease bundle 使用
.github/workflows/      # CI / Integration / Prerelease / Release
docs/                   # 用户文档（user-guide.md）+ 本地开发/发布资料（已忽略）
```

## 3. 核心 crate：`aliasmgr-core`

文件职责（按大致依赖顺序）：

| 文件 | 作用 |
|---|---|
| `config.rs` | `AppConfig`/`AppPaths`/`ShellRuntimeConfig`/`ShellPathOverrides`；配置根解析、校验、原子加载/保存、语言归一、路径展开 |
| `model.rs` | `AliasRecord`、`TargetType`、`ShellKind`、`PathMode`、`PathOrigin`、`RestrictionMode`、`PathRestriction`、`normalize_restriction`、`record_checksum` |
| `validation.rs` | 别名名/保留名/参数模板/限行路径校验；`validate_alias` |
| `migrations/` | SQLite 迁移：`0001_initial.sql`、`0002_restriction.sql`；顺序 runner，`CURRENT_VERSION = 2` |
| `storage.rs` | `Database`：CRUD、事务、checked update/delete、tombstones、shell_state、override 记录、导入原子写入、可靠性检测 |
| `service.rs` | `AliasService`：list/search/tag_counts/create/update/delete/rename/set_enabled 及 checked 版本 |
| `fsutil.rs` | `write_atomic`（同目录临时文件+rename、权限/符号链接/umask/父目录 fsync）、`file_sha256` |
| `executor.rs` | 结构化 argv 展开、`{{args}}`、working dir/env、Batch 元字符拒绝 |
| `shells/common.rs` | loader 安装/移除/位置/标记块比较、原子 profile 备份写入、shell 路径/权限辅助、`render_loader` |
| `shells/bash.rs` | Bash/Zsh 渲染（含限行守卫、cwd/env 包装、简单 alias/函数） |
| `shells/zsh.rs` | 复用 Bash 渲染器 |
| `shells/powershell.rs` | PowerShell 5.1/7 渲染（含限行守卫、canonical path helper、`$PSCmdlet.WriteError` 高级函数） |
| `shells/mod.rs` | 适配器分派（`render_alias` 等） |
| `sync.rs` | 生成/同步编排：`SyncCoordinator`、`sync_config_dir*`、`sync_shells`、`referenced_shells`、`current_revision`、`ShellContentStatus`、`reload_command`、journal 判定/恢复 |
| `syntax.rs` | 生成脚本语法检查（bash/zsh/powershell，尽力而为） |
| `integration.rs` | Shell loader 目标解析、候选路径、状态检查（missing/valid/stale/other-root/unreadable/unsafe/shared）、安装/卸载、错误码、`same_loader_target` |
| `detection.rs` | Shell 检测：PATH + 已知路径 + 手动 executable、版本探测超时、WSL 标记、`detect_shells` |
| `shell_setup.rs` | 首次集成/启用/影响预览：`ShellSetupPlan`、`plan/apply_shell_setup`、`LoaderAction*`、`shell_readiness_problems*`、`CLEAR_OVERRIDE`、enabled/seen 持久化 |
| `doctor.rs` | 结构化诊断 `diagnose()`（DB/生成文件/checksum/过期/同步错误/loader/可靠性），CLI/GUI/TUI 共用 |
| `uninstall.rs` | retain/purge 卸载 plan/apply（只读 plan、先 preflight、loader 清理、purge 白名单、备份/目标保护、错误报告） |
| `transfer.rs` | JSON/TOML 导出/导入信封、敏感 env 过滤、冲突策略、`powershell_casefold_conflict` |
| `search.rs` | 搜索/模糊/字段/标签过滤（AND）/排序/limit |
| `bulk.rs` | 批量启停/删除/标签的 core API，逐项 revision 检查、tombstone、部分失败 |
| `lock.rs` | 文件锁（同步锁） |
| `rotation.rs` | 备份保留/轮转 |
| `error.rs` | `AliasError` 及跨层错误分类（CLI 映射到退出码） |

关键不变量（修改代码时必须保持，并补对应测试）：

- `aliases.db` 是唯一事实来源；任何前端不得另建数据库/缓存事实来源。
- 写入前必须通过 `validate_alias`；`AliasRecord.revision` 乐观并发；checked 写操作拒绝静默覆盖外部修改。
- 保存别名后由 `sync_config_dir*`/`sync_shells` 同步；自动同步失败时 DB 已提交，返回 `PartialSync`（CLI exit 10）。
- loader 只修改标记块；畸形/不成对/重复 marker 拒绝（`UnsafePath`）；卸载绝不删除目标文件/备份/config（purge 只删固定白名单）。
- 所有生成代码避免 `eval`/`Invoke-Expression`；路径/参数用单引号/PowerShell 双写单引号转义。
- SQLite 必须 bundled >=3.51.3（当前 3.54.1），避免 WAL-reset 多连接损坏；升级依赖前检查。
- `shells/common.rs` 的 loader 标记/备份/写入原语被 `integration`、`shell_setup`、`uninstall` 复用，不要复制。
- `sync.rs` 的 revision/锁/journal/备份/渲染由 CLI/GUI/TUI 共用；改动需同时考虑自动同步与 partial failure。

## 4. CLI（`aliasmgr-cli`）

- `main.rs`：clap 解析，语言预读 + 分发到 `commands::*`，退出码映射。
- `cli.rs`：`Cli`/`Command`/参数定义（英文权威帮助文本/derive）。
- `cli_i18n.rs`：方案 B 本地化：预解析 `--config-dir`/env、构建本地化 clap Command、en/zh 帮助/默认值/可选值、消息表。
- `commands.rs`：add/get/list_query/remove/enable/update/rename/find_query/sync/reload/doctor/shell_*/import/export/uninstall/language；auto-sync、preflight、loader 操作、语言读写。
- `messages.rs`/`output.rs`/`exit_code.rs`：消息、表格/JSON 输出、错误码映射。
- Cargo features：`default = ["tui"]`，`tui = ["dep:aliasmgr-tui"]`；`--no-default-features` 构建纯 CLI；`aliasmgr tui` 在无 feature 时返回本地化错误。

## 5. TUI（`aliasmgr-tui`）

| 文件 | 作用 |
|---|---|
| `lib.rs` | `run`、事件循环（250ms poll + dirty redraw）、非 TTY 检查、panic hook 安装 |
| `terminal.rs` | raw mode/alternate screen RAII、恢复/panic 链、非交互错误（本地化） |
| `app.rs` | 应用状态机：屏幕/模态/焦点/键分发、Jobs、外部变更轮询、auto-sync、语言切换、Shell setup/notice、卸载流程 |
| `data.rs` | 从 DB/shell_state/doctor 构建 Snapshot（别名、四层状态、loader、tags） |
| `model.rs` | 编辑器/过滤/排序/草稿/校验模型 |
| `ui.rs` | ratatui 渲染（列表/详情/编辑/预览/Doctor/同步/导入导出/设置/卸载/Shell setup、渲染测试） |
| `i18n.rs` | TUI en/zh 文案、Doctor code 映射、language_for_root、非交互错误 |
| `keybar.rs` | 分组快捷键栏（键强调、分组 `│`/组内 `·`、ASCII 回退、自适应折行） |
| `shell_setup_ui.rs` | Shell 集成状态机/面板/影响确认模态/loader 高级操作；被 CLI doctor 复用 |
| `uninstall_ui.rs` | TUI 卸载状态机（Retain/Purge/二次确认/结果/重开 DB 逻辑） |
| `import_export.rs`/`settings.rs`/`input.rs`/`text.rs`/`theme.rs` | 导入导出屏幕与作业、共享 config 编辑、文本输入、CJK 截断、主题/颜色/ASCII |

TUI 不直接写 DB/Shell profile（除通过 core 服务/集成）；所有业务复用 core；`Screen::*` 与 `App::dirty` 驱动重绘；后台操作走 `Jobs` 线程 + mpsc。

## 6. GUI（`aliasmgr-gui`）

- `src-tauri/src/main.rs`：Tauri builder；`--uninstall` 无头分发在 Tauri 启动前（`headless_uninstall.rs`）。
- `src-tauri/src/commands.rs`：所有 Tauri commands（别名/搜索/同步/Doctor/设置/导入导出/Shell setup/loader 操作/卸载/预览/配置），async 避免阻塞 UI；DTO 映射（`AliasDto`、`ShellSetup*`、`LoaderAction*`、`Uninstall*`）。
- `src-tauri/src/headless_uninstall.rs`：安装版 GUI 的卸载 helper（参数解析、SYSTEM/路径拒绝、日志、退出码、输出摘要），被 NSIS/MSI hook 调用。
- `src-tauri/tauri.conf.json`：bundle + NSIS/WiX 配置；`installer-hooks.nsh`（NSIS 卸载前 hook）、`uninstall.wxs`（WiX 自定义动作/fragment）。
- `ui/src/`：React/Vite 前端；`App.tsx`、`lib.ts`（纯 helper/校验/调用）、`i18n.ts`、`components/`（AliasTable/AliasWizard/SearchBar/TagFacet/TagInput/ImportPanel/Sync/GeneratedFilePanel/DoctorPanel/SettingsPanel/ShellSettingsPanel/ShellSetupWizard/ShellStartupBanner/ShellLoaderDialog/UninstallPanel/StatusDrawer 等）。
- GUI crate 是独立 workspace（`src-tauri/Cargo.toml` 内有空 `[workspace]`），不能直接从根 workspace 运行；用 `--manifest-path`。
- 真实窗口验收为人工项；UI 测试为纯 helper/source contract（无 DOM renderer 依赖）。

## 7. 数据流与主要交互

```text
CLI/GUI/TUI
  ├─ AliasService/Database (SQLite <root>/aliases.db; migrations)
  ├─ AppConfig/AppPaths (<root>/config.toml; atomic save; language/auto_sync/enabled/seen/executables)
  ├─ sync_config_dir* / SyncCoordinator
  │    ├─ shells::{bash,zsh,powershell} render  -> generated/*
  │    ├─ syntax::check -> backup/temp/rename -> shell_state
  │    └─ auto-sync after writes (add/update/remove/rename/enable/disable/import)
  ├─ integration / shell_setup / detection
  │    ├─ detect all 4 shells (PATH/known/manual/WSL/timeout)
  │    ├─ loader_status/install/uninstall (marked block only; backup/retention)
  │    └─ plan/apply setup or loader action, enabled/seen persistence
  ├─ doctor::diagnose (CLI/GUI/TUI shared)
  ├─ transfer (JSON/TOML import/export, sensitive env filtering)
  ├─ search/bulk (tag AND, sorting, bulk CRUD)
  └─ uninstall::{plan,apply} (CLI/GUI/TUI/headless installer helper)
```

- 语言模式存 `runtime.language`；CLI 方案 B 预读配置；TUI 在启动/`R`/设置读取；GUI 在挂载/focus/visibility 重读（不覆盖未保存草稿）。
- 限制（限行）由生成 script 的守卫执行；核心仅保存/校验路径；详见 `docs/user-guide.md`。

## 8. 构建环境与命令

环境：

- Windows：Git Bash 可 `export PATH="/d/mingw64/bin:$PATH"`（rusqlite bundled SQLite 需要 gcc）。Node 仅 GUI 前端。
- Linux：`cargo`、GUI 需要 WebKitGTK 4.1 / libgtk-3-dev；CI 用 ubuntu-24.04。
- 远程测试机：`ssh guest_homeserver`（Ubuntu 22.04，Bash/Zsh；无 cargo；可临时安装 rustup 到 `/tmp`，用完删除）。**不要修改真实环境变量/注册表/真实 Shell profile。**
- 真实 Shell 测试：PowerShell 5.1 与 pwsh 7 在 Windows 本机；Bash/Zsh 通过 SSH `guest_homeserver`（连接配置见本机 SSH config / 本地 `CLAUDE.md`）。

常用命令：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p aliasmgr-core -p aliasmgr-cli -p aliasmgr-tui
ALIASMGR_CONFIG_DIR=<temp> cargo test --workspace   # cli_layers 需要隔离配置
cargo test -p aliasmgr-cli --no-default-features
cargo build --release -p aliasmgr-cli
cargo build --release -p aliasmgr-cli --no-default-features
# GUI
cargo metadata --locked --manifest-path crates/aliasmgr-gui/src-tauri/Cargo.toml
cargo test --locked --manifest-path crates/aliasmgr-gui/src-tauri/Cargo.toml
cd crates/aliasmgr-gui/ui && npm ci && npm test && npm run typecheck && npm run build
```

验证脚本（`scripts/verify-*.sh/.ps1`）被 CI/Integration 与 prerelease 使用，且会随检查包提供；不是“仅本地脚本”，必须保留。当前没有仅本地且被跟踪的脚本；`test/`、`.claude/`、`.worktrees/` 等已忽略。

## 9. 已知限制与后续路线

详见 `docs/user-guide.md`（用户可见限制）与 `docs/post-mvp-roadmap.md`（本地提升路线）。重点：

- 批量仅 TUI；标签过滤仅 AND；导入 Ask/Skip 无逐条冲突提示；导出全部无选择。
- MSI 无 Retain/Purge 交互提示（仅 `ALIASMGR_PURGE=1`）；NSIS 提示英文/升级 hook caveat；deb/AppImage `postrm` 仅提示。
- 限行是防护栏不是沙箱；WSL 需发行版内集成；真实终端/CJK/PTY 差异未完全自动化。
- `default_shell`/`allow_relative_paths` 仅持久化未参与行为；嵌套未知 config 字段不保留。
- committed-journal 重新渲染路径未执行语法检查（不可达，未来工作）。
- 真实 GUI 窗口、真实 VM 安装/卸载、真实 Profile/OneDrive/ACL 为人工验收待办（`docs/manual-acceptance.md`）。
