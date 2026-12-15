# Architecture

Alias Manager is a Rust workspace. `aliasmgr-core` owns the domain model, validation, storage, execution and shell adapters; the CLI, TUI and GUI layers call the core API.

The current pre-GUI CLI boundary targets Bash, Zsh, PowerShell 5.1 and PowerShell 7. Tauri 2 Linux builds require WebKitGTK 4.1 and related GTK dependencies; GUI compilation and interaction are a separate later gate. CI uses Ubuntu 24.04 for core checks. Linux packaging targets Ubuntu 22.04 for glibc compatibility.

SQLite with the bundled feature is the configuration source of truth. Shell files are rebuildable derived artifacts. The workspace pins `rusqlite 0.41.1` / `libsqlite3-sys 0.39.1`, bundling SQLite 3.54.1. SQLite 3.7.0–3.51.2 without the 3.44.6/3.50.7 backports contain the documented WAL-reset corruption bug when multiple connections write/checkpoint in separate threads or processes. This project requires/bundles >=3.51.3 (currently 3.54.1). The TUI subset retry also reuses the job's existing database connection for shell-state writes to keep the live connection count as low as practical.

CLI, the TUI (`crates/aliasmgr-tui`) and the Tauri GUI resolve the configuration root through the same `AppPaths::discover` and open the same `<config-root>/aliases.db`. No frontend keeps its own database or a second copy of record state; there is exactly one SQLite file per configuration root.

## Language mode

`runtime.language` in the shared `config.toml` is the only persisted language mode; the default is `en` and the supported values are `en` and `zh`. `aliasmgr-core` owns `default_language()` and `normalize_language()`: a configuration written before the key existed loads as `en`, and an unsupported persisted value is normalized to `en` during `load_config` (validation still rejects unsupported values constructed in memory before a save). No environment variable or registry value is used.

The CLI (`crates/aliasmgr-cli/src/cli_i18n.rs`) implements scheme B: before clap parses, it scans raw arguments for `--config-dir <PATH>`/`--config-dir=<PATH>` (last wins), else a non-empty `ALIASMGR_CONFIG_DIR`, else the platform default through `AppPaths::discover`; it reads the configuration permissively and falls back to `en` on any error. Help text is localized by walking the clap command tree built by the derive macros and overriding presentation strings by stable command path and argument id, including complete localized default/possible-value lines for every enum argument, section headings, and usage/subcommand placeholders; command/argument ids, value parsers, parsing behavior, and exit codes are unchanged. CLI user messages and CLI-generated errors come from the same `cli_i18n` table, keyed by the selected mode.

The GUI and TUI read and write the same `runtime.language` value through shared `AppConfig`; their language packs are frontend-owned and may differ from the CLI pack. The GUI defaults to `en` and normalizes unknown values to `en`. On window focus and `visibilitychange` (visible), the GUI re-reads `config_get`; clean Settings adopt the new language and shared settings, while a dirty/busy Settings draft is never clobbered. While dirty, `decideExternalLanguage` compares the external value against the persisted baseline reported from `SettingsPanel.loaded.language` (not the live UI draft): unchanged external values are ignored, and a real external change records a deferred snapshot plus notice that is re-read once the editor becomes clean.

The TUI owns complete `en`/`zh` packs in `crates/aliasmgr-tui/src/i18n.rs`, keyed by a compile-time-complete `Key` table. Startup reads `runtime.language`; `L` in Browse or the Settings language field switches immediately, repaints and persists the shared config through core validation (a failed write keeps the old language). `R`/opening Settings reload the shared mode, so CLI/GUI changes apply without restart, while an idle TUI is not pushed updates. Doctor findings and actions are localized by stable `code` with core-message fallback for unknown codes; the two `stale` remedies are pinned as `aliasmgr_core::doctor::STALE_ACTION_SYNC` / `STALE_ACTION_MANUAL`, the documented cross-crate localization contract. Footer, modal, Settings, Import/Export and Shell setup key bars share a grouped styled renderer (`crates/aliasmgr-tui/src/keybar.rs`): accent+bold shortcuts, neutral/dim labels, dim `│` only between groups and `·` inside groups (ASCII `|`/`-`), whole-token wrapping, whole low-priority-group dropping on narrow widths, a persistent status line and text/`!` destructive markers so meaning never depends on colour.

## TUI layer

`crates/aliasmgr-tui` is an optional dependency of `aliasmgr-cli` behind the
default-on `tui` feature. It depends on `aliasmgr-core` only (never on the CLI
or GUI), and adds just `ratatui`, `crossterm` and `unicode-width`. With
`--no-default-features` the CLI builds without these crates.

The TUI is a presentation and input-state layer:

- Reads and writes go through `AliasService` / `Database`. Optimistic
  concurrency uses `AliasService::{update_checked, delete_checked,
  rename_checked, set_enabled_checked}`, which add a revision guard to the
  database `UPDATE`/transaction. Those transactions use `BEGIN IMMEDIATE` so a
  concurrent commit waits instead of surfacing `SQLITE_BUSY_SNAPSHOT`. A rename or a removed shell retires the old
  name through the same tombstone rules as the CLI.
- Search/filter/sort and tag facets use core `search`/`SearchQuery` and
  `AliasService::tag_counts`; the TUI does not count or filter tags itself.
  The tag facet lists every tag with its count and applies AND semantics
  matching CLI repeated `--tag`. TUI sorting covers every core `SortField`
  (`name`, `updated_at`, `created_at`, `target_type`, `enabled`) plus
  descending; core `search` keeps relevance primary when a query is present
  and uses the selected sort/direction as the deterministic secondary order,
  then the core tie-break (name ascending, updated_at descending). The CLI/GUI
  `find` default (name ascending) is unchanged.
- Bulk multi-select (TUI `v`) calls core
  `AliasService::{bulk_set_enabled, bulk_delete, bulk_add_tags,
  bulk_remove_tags}` in `crates/aliasmgr-core/src/bulk.rs`. Each selected
  `BulkTarget` carries the id, expected revision and display name; every item
  is checked independently through the same validated/checksummed/checked CRUD
  path (and the same per-shell tombstone transaction for deletes), returning a
  per-item `Updated`/`Skipped(reason)`/`Conflict`/`NotFound`/`Error` outcome and
  the stored shells for changed items. A stale revision or externally deleted
  record is reported and never overwritten; partial failures do not roll back
  earlier items. Tag add/remove normalizes through core `normalize_tags`
  (trim, drop blanks, dedupe, preserve order). The TUI accumulates the changed
  items' shells (old ∪ affected for the shell-preserving operations), starts
  one background `AutoSync` when `runtime.auto_sync` is on and no other job is
  running, and shows a scrollable per-item result screen. The CLI and GUI do
  not expose bulk commands/UI yet; they can reuse the same core APIs.
- Sync uses `sync::sync_config_dir_collect_io`, so per-shell results, the
  monotonic revision, lock, backups, journal and atomic writes stay in core.
  Sync and Doctor actions run on a `std::thread` and report through an `mpsc`
  channel; one job writes at a time and the UI never blocks. After a successful
  create/update/delete/rename/enable-disable, `runtime.auto_sync = true` starts
  one `AutoSync` job for the affected shells (old ∪ new for updates); a
  confirmed import starts one full `AutoSyncAll`. Auto-sync reuses the same Jobs
  worker and core sync lock, refuses to start while another job is running, and
  reports per-shell results without rolling back the database write.
- Doctor uses `doctor::diagnose`; loader status probing uses `integration`;
  previews use `SyncCoordinator::render_shell`; reload commands come from
  `sync::reload_command`.
- Shell integration is the shared `shell_setup` state machine in
  `crates/aliasmgr-tui/src/shell_setup_ui.rs`. `run_shell_setup` runs it
  standalone for interactive `aliasmgr doctor`; the `aliasmgr tui` app embeds
  the same `SetupApp` as `Screen::ShellSetup` for first-run, startup repair, the
  settings panel and the strict add/edit preflight. Loader/marker/backup/sync
  policy stays in core; the TUI only drives detection rows, selections, preview
  and confirmation. Startup detection runs on a read-only `mpsc` worker, not on
  the Jobs writer, so the browser stays usable while versions probe.
- The editor's shell labels (`enabled`/`disabled`/`not installed`/loader
  invalid) are display projections of cached detection + live loader status.
  Save runs `shell_setup::shell_readiness_problems` before the database write;
  a blocked save keeps the draft and suspends the editor while the setup screen
  is open, then restores it.
- TUI copy goes through `i18n.rs`; language state lives in `App.lang`, Settings/Import/Export/Shell setup state and the background job language captured at start, and all language writes go through core `AppConfig::load_config`/`validate`/`save`. Doctor finding codes are mapped to TUI-owned messages/actions with core fallback.
- At startup an interrupted sync journal is recovered through
  `SyncCoordinator::recover_pending_operations` under the shared sync lock;
  the TUI does not implement its own recovery.
- The event loop uses crossterm `poll(250ms)` and a dirty flag; there is no
  timer-driven redraw. Raw mode and the alternate screen are owned by an RAII
  session and a panic hook chains a best-effort restore before the previous
  hook.
- The TUI re-reads the database on every refresh and polls a cheap SQLite
  fingerprint for external CLI/GUI writes. It never treats its cached snapshot
  as the source of truth.
- Uninstall (`crates/aliasmgr-tui/src/uninstall_ui.rs`) renders the shared core
  plan/report with `en`/`zh` keys and the grouped key bar, ignores text keys
  while the worker runs, and exposes the shared background `Jobs` worker
  (`JobKind::Uninstall`) with the same one-job-at-a-time rule. No reload or
  shell restart is ever triggered.
- The same crate exposes `run_shell_setup`, the interactive `aliasmgr doctor`
  Shell integration screen. It is reached from the CLI when the `tui` feature
  is enabled and gives the
  `--no-default-features` build a line-based fallback instead of crossterm.

## Shell detection and setup

`aliasmgr-core` owns shell integration policy so the CLI, TUI and GUI cannot
drift:

- `detection::detect_shells(&AppConfig)` returns all four supported shells with
  executable, detected flag, source (`manual`, `path`, `known_path`, `wsl`,
  `not_found`), optional version and a WSL marker. Manual
  `shells.executables` entries win over `PATH`, which wins over known install
  paths. Probes are read-only and bounded by a short timeout; a failed probe
  only leaves the version unknown.
- `config::ShellPathOverrides` persists the user's `enabled` intent using the
  stable `ShellKind::as_str()` spellings, plus the existing profile overrides,
  the optional `shells.executables` map, and `shells.seen` (last dismissed
  executable per shell so startup prompts do not repeat until the path
  changes). Loading a legacy configuration leaves `enabled`/`seen` empty;
  nothing is enabled without an explicit user action.
- `shell_setup` owns `enabled_shells`, `set_enabled_shells`,
  `set_shell_enabled` (re-reads config and toggles one shell, preserving
  concurrent enables), `mark_shells_seen`, `plan_shell_setup` (read-only plan
  with loader target/status and next action), `preview_loader` (block and path
  without writing), and `apply_shell_setup` (persist intent/overrides, install
  via `integration`, sync via `sync`). Bash/Zsh loader defaults come from the
  user home (`$HOME/.bashrc` / `.zshrc`), not the config root; the old
  config-root RC is retained only as an uninstall candidate. Override paths are
  expanded from a leading `~` and must be absolute; the `CLEAR_OVERRIDE`
  sentinel removes a stored executable/profile override and falls back to
  defaults. It reuses the existing loader marker, backup, lock, journal and
  revision code instead of duplicating it.
- R2.2 per-shell loader actions add `LoaderAction::{InstallRepair, Uninstall}`,
  `plan_loader_action`/`plan_loader_action_with_installation` (read-only impact
  preview: resolved target, current block state, shared-profile list, predicted
  block change, enabled-intent change, backup directory/keep and blocker) and
  `apply_loader_action` (confirmed; loader first, then `set_shell_enabled`,
  matching CLI ordering; idempotent; only the marked block, `shells.enabled`
  and — when uninstall disables a detected shell — `shells.seen` change; a
  profile change that succeeds before a config-save failure remains applied
  with intent unchanged and is surfaced by a status refresh in the front
  ends). Same-target detection resolves path spellings, symlinks and Windows
  ASCII case; backup retention reports `backups.rc_keep.max(1)` because a fresh
  backup is always protected. `integration::inspect_loader_with_config` supplies
  the rich read-only `LoaderBlockState` classification (missing/valid/stale/
  other config root/unreadable/unsafe/unavailable/error) and the current
  managed block using the existing marker/path code; no marker or path logic is
  duplicated in `shell_setup` or the front ends. WSL launcher rows are blocked
  before writing; unreadable/unsafe/config failures propagate from
  `integration` and leave enabled intent unchanged. Shared profiles are a
  caveat, not an automatic refusal.
- R2.4 shared retain/purge uninstall lives in `crates/aliasmgr-core/src/uninstall.rs`.
  `UninstallMode::{Retain, Purge}`, `plan_uninstall`/`plan_uninstall_for`
  (read-only impact preview: resolved loader candidates from
  `integration::loader_candidates` with present/missing/shared/unsafe/
  unreadable state, existing generated files, database/journal, the purge
  deletion whitelist, retained backup directories/config, explicit
  target-files-never-deleted, warnings and blockers) and
  `apply_uninstall`/`apply_uninstall_for` are shared by CLI, GUI and TUI.
  Planning never writes. Apply validates/cleans every profile in memory before
  any write, aborts with no writes on blockers (unsafe/unreadable profiles) or
  preflight read/marker failures, backs up rewrites through
  `common::write_profile_content_with_keep_backup` with `backups.rc_keep`,
  and only then removes the fixed purge whitelist (`generated/bash.sh`,
  `generated/zsh.sh`, `generated/powershell5.ps1`,
  `generated/powershell7.ps1`, `aliases.db`, `operation.journal`). Backups,
  `config.toml`, unrelated files and referenced target files are never
  deleted. Runtime failures are collected in `UninstallReport::errors`
  (`is_success()`), with a loader write failure skipping the purge; repeating
  either mode is idempotent. Shared-profile warnings and same-target path
  comparison reuse `integration::same_loader_target`; backup directory/keep
  helpers are shared with loader actions. The CLI exposes `--retain` as the
  explicit default (conflicting with `--purge-aliases`); the GUI preview
  command returns the serializable plan DTO and `UninstallPanel` renders the
  loader/purge/retained/blocker impact before confirmation; the TUI adds
  `Screen::Uninstall` (`crates/aliasmgr-tui/src/uninstall_ui.rs`) with a
  choose → confirm (→ final purge confirmation) → background job → result
  flow. Because the TUI holds an open SQLite handle, it swaps in an in-memory
  placeholder and drops the real connection before the worker runs so purge
  can delete `aliases.db`/WAL cleanly; after retain it reopens the existing
  database, while after purge it keeps the placeholder on the result screen
  and creates a fresh empty database only when returning to Browse.
- R2.5 installer integration reuses that same core plan/apply through the
  installed GUI binary's headless `--uninstall` mode
  (`crates/aliasmgr-gui/src-tauri/src/headless_uninstall.rs`, dispatched in
  `main.rs` before Tauri starts; no CLI sidecar is bundled). The helper parses
  `--uninstall [--retain|--purge-aliases] [--yes] [--config-dir PATH]
  [--user-profile PATH] [--log PATH|--log-temp] [--notify-on-failure]`, emits
  no-secret summary lines and stable exit codes (0/2/6/12/13/14), refuses
  SYSTEM/other-user `systemprofile` contexts, and passes an explicit home into
  `aliasmgr_core::uninstall::*_with_home` /
  `integration::loader_candidates_with_home` instead of mutating process
  environment variables. `tauri.conf.json` wires
  `bundle.windows.nsis.installerHooks = "installer-hooks.nsh"` (NSIS
  `NSIS_HOOK_PREUNINSTALL`: Tauri `CheckIfAppIsRunning` before any prompt or
  cleanup, interactive Yes/No with default retain and explicit No/cancel
  branches, `/P`/`/UPDATE` parsed from `$CMDLINE`, silent/passive default
  retain, `/ALIASMGR_PURGE=1`, `/UPDATE` skip, missing/failure warnings with
  residual locations, `nsExec::ExecToLog`) and
  `bundle.windows.wix.fragmentPaths = ["uninstall.wxs"]` +
  `componentGroupRefs = ["AliasMgrUninstallActions"]` (WiX fragment with
  secure property `ALIASMGR_PURGE`, four immediate `FileKey="Path"` custom
  actions before `RemoveFiles`, uninstall-only/non-upgrade conditions,
  `UILevel`-gated failure notification; no MSI UI prompt, default retain,
  purge via `msiexec /x <msi> ALIASMGR_PURGE=1`). See `docs/uninstall.md`.
- The interactive doctor previews every shell that will be applied and applies
  exactly that previewed set; a checked shell that still needs a path blocks
  the confirmation instead of being written un-previewed.
- `shell_readiness_problems` is the shared preflight rule: a target shell must
  be in `shells.enabled` and its loader block must verify. Both the GUI save
  commands and the CLI `add`/`update` call the same core function (the CLI uses
  `shell_readiness_problems_with(..., check_loader = !no_sync)` and keeps its
  `ShellNotReady` exit 12 / `--allow-missing-loader` behavior). The GUI is
  strict: a blocked save writes nothing and keeps the draft.
- The GUI (`crates/aliasmgr-gui/src-tauri/src/commands.rs`) exposes read-only
  `shell_status` / `shell_startup_state`, plan/preview `shell_setup_plan`,
  confirmed `shell_setup_apply`, per-shell `shell_set_shell_enabled`,
  `shell_set_enabled`, `shell_dismiss_detected`, `shell_setup_skip`,
  `preflight_alias_shells`, and the R2.2 loader action pair
  `shell_loader_plan` / `shell_loader_apply` (both async; map failures to
  stable `loader_*` codes). `ShellSettingsPanel` renders the per-shell actions
  and the `ShellLoaderDialog` impact confirmation. Heavy commands use
  `#[tauri::command(async)]` so detection, CRUD and sync run off the UI thread.
  `shell_startup_state.first_run` is true only when `config.toml` is absent;
  skipping writes an empty configuration so later launches show a compact notice
  instead of the full wizard. Startup reports `invalid_enabled` (enabled but
  missing executable or loader invalid) and `newly_detected` (detected, not
  enabled, non-WSL, and not dismissed at the current executable path) without
  writing anything.
- The TUI settings shell panel (`crates/aliasmgr-tui/src/shell_setup_ui.rs`,
  `SetupOrigin::Settings`) adds `i`/`u` for the same core loader actions. A
  read-only `LoaderConfirm` modal shows the shared plan and requires `y`;
  `n`/`Esc` cancels. Blocked plans (WSL, unsafe/unreadable/unavailable/config)
  are reported in the status line without opening a modal; confirmed actions
  refresh rows/plans and report results through the existing result state.
- Each `shell_setup_apply`/`shell_setup_plan` call delegates path, marker,
  backup, lock and journal handling to `integration`/`sync`; the GUI never
  edits profile text itself. The status scan reports probed versions; previews
  reuse the shared planner and do not add a version field of their own.
- GUI writes use the same post-commit auto-sync contract as the CLI:
  `create`/`update` sync old ∪ new shells, `delete` syncs the removed record's
  shells (tombstones), and confirmed imports sync all referenced shells once.
  `update_alias` honors the stored revision and retires removed shells through
  `AliasService::update_checked`. Per-shell failures, orchestration errors and
  missing loader blocks (`loader_installed = false`) are returned in
  `AutoSyncDto` so the UI can warn that new terminals will not load the file;
  preview never syncs. The App loads startup shell status once and passes those
  rows to the Settings panel and alias wizard, which only fetch on demand when
  no rows are available.

After a successful CLI alias write, `commands::sync_after_write` computes the
affected shells (old ∪ new for `add`/`update`, bound shells for
`remove`/`rename`/`enable`/`disable`) and calls `sync::sync_shells` once when
`runtime.auto_sync` is true. A confirmed import syncs all referenced shells once
through `sync::sync_config_dir`. A per-shell or orchestration failure is
reported as `PartialSync` (exit 10) after the database commit; the generated
file and `shell_state` remain the source of truth for diagnostics.

## Data model and storage

`AliasRecord` carries `description`, `tags`, and an optional `restriction` (`PathRestriction { mode: whitelist|blacklist, paths }`) in addition to the execution fields. The SQLite `aliases` table stores `description` and `tags_json` directly; `restriction_json` stores the serialized restriction or the literal JSON `null`. `serde` treats `restriction` as optional (`#[serde(default)]`, skipped when `None`), so records written before the field existed keep their `record_checksum` unchanged and still import.

## Migrations

`migrations::migrate` applies ordered `(version, sql)` pairs strictly newer than `PRAGMA user_version` inside one transaction, records each applied version in `schema_migrations`, then advances `user_version`. `CURRENT_VERSION` is 2:

- `0001_initial.sql`: base tables and indexes.
- `0002_restriction.sql`: `ALTER TABLE aliases ADD COLUMN restriction_json TEXT NOT NULL DEFAULT 'null'`.

A v1 database therefore runs only `0002`; a fresh database runs both. `SchemaTooNew` is preserved for databases ahead of `CURRENT_VERSION`.

## Restriction rendering

Restrictions are enforced by generated wrapper code, not by the CLI at runtime:

- `common::is_simple_alias` and `powershell::is_simple_alias` return false when a restriction is present, so the alias is always a wrapper function rather than a native `alias`/`Set-Alias`.
- Bash and Zsh emit the same guard at the top of every wrapper (including `change_directory`), before the command, working-directory subshell, and environment subshell. The guard resolves the invocation directory with `pwd -P`, canonicalizes each configured directory by `cd`-ing into it in a subshell, skips missing directories, and compares at component boundaries (`dir` or `dir/*`), treating a filesystem root as matching everything. A configured directory that resolves to `/` after `cd` + `pwd -P` is treated as a universal root even when Git Bash substituted its MSYS install path for the original `/` argument. On Git Bash/Cygwin it additionally runs both values through `cygpath -m` and compares case-insensitively; if `tr` fails, the comparison falls back to the original non-empty values. Whitelist denies when nothing matched; blacklist denies when anything matched. All state uses `local __aliasmgr_*` variables, paths are single-quoted with `quote_posix`, and no `eval` is used.
- PowerShell emits the equivalent guard inside `function global:<name>` before `Push-Location` and environment changes. A shared `__aliasmgr_canonical_path` helper is emitted once per generated file: it resolves symlinks/junctions with `DirectoryInfo.ResolveLinkTarget` on .NET 6+/PowerShell 7, falls back to a Win32 `GetFinalPathNameByHandleW` P/Invoke on Windows PowerShell 5.1, and falls back to the lexical full path when neither works. The guard refuses non-FileSystem locations such as `HKLM:\`, trims trailing separators, and compares full paths with `OrdinalIgnoreCase` on Windows and `Ordinal` elsewhere. Restricted wrappers are advanced functions (`[CmdletBinding()]`, `ValueFromRemainingArguments`) so `$PSCmdlet.WriteError` makes `$?` false; `$global:LASTEXITCODE = 1` is set before the error is written, so `-ErrorAction Stop` still observes 1. No `Invoke-Expression` is used.

## Transfer format

One JSON/TOML envelope (`format_version`, `exported_at`, `exported_by_version`, `aliases`) is the single import/export format for Bash, Zsh, PowerShell 5.1, and PowerShell 7. Each record lists its target `shells`; shell-specific definitions are regenerated from the record rather than stored in the file. `restriction` travels with the record and is revalidated on import.
