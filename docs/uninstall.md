# Uninstall

`aliasmgr uninstall` removes Alias Manager's marked loader blocks and optionally
its managed data. The CLI, GUI and TUI all use the same shared core plan/apply
(`aliasmgr_core::uninstall::{plan_uninstall, apply_uninstall}` and their
`_for`/`_with_home` variants); no front end duplicates marker, path, backup or
purge logic.

## Modes and impact preview

- **Retain** (default, also explicit `--retain`): removes only marked loader
  blocks. `aliases.db`, `generated/*`, `operation.journal`, `config.toml` and
  backups are kept; generated definitions continue to work without Alias
  Manager.
- **Purge** (CLI `--purge-aliases`, GUI/TUI `Purge`): additionally deletes the
  fixed whitelist `generated/bash.sh`, `generated/zsh.sh`,
  `generated/powershell5.ps1`, `generated/powershell7.ps1`, `aliases.db` and
  `operation.journal`. It never deletes referenced target files, `config.toml`,
  backups or unrelated files.
- Planning is read-only and reports every resolved loader candidate (configured
  override, platform default and the legacy config-root RC fallback for
  Bash/Zsh) with its state: `missing`, `present`, `shared`, `unsafe` or
  `unreadable`; existing generated files, database and journal; the purge
  deletion list; retained config-root backup directories and `config.toml`;
  whether a profile backup will be created before rewrite (`<profile parent>/
  backups/rc`, effective keep `backups.rc_keep.max(1)`); shared-profile
  warnings; and blockers. It always states that referenced target files are
  never deleted.
- `--retain` and `--purge-aliases` conflict at parse time. `--yes` is required
  for purge in a non-interactive process (otherwise `ConfirmationRequired`,
  exit 14); retain does not require confirmation.

## Apply semantics

1. Loader cleanup runs first. Profiles are read and cleaned in memory before
   any write; an unsafe (unpaired, duplicated, out-of-order) or unreadable
   profile is a blocker and aborts with no writes, no backups and no purge.
   A profile is rewritten only when a block was removed, with a backup under
   `<profile parent>/backups/rc` rotated by `backups.rc_keep` and the existing
   backup-retention rules. Shared profiles are rewritten once.
2. Only after all loader profiles succeed does purge delete the whitelist. A
   loader write failure skips the purge and is reported; a file deletion
   failure is recorded while the remaining whitelist entries are attempted.
   Runtime failures are returned in the report (`errors`) and produce a
   non-zero CLI exit / visible GUI/TUI result rather than a fake success.
3. Both modes are idempotent: repeating them with nothing left to do succeeds
   without rewriting profiles or creating backups.
4. The uninstall process never deletes, moves, or edits referenced EXE, BAT,
   CMD, Python, PowerShell, Shell, or JAR targets, `config.toml`, backups or
   unrelated files.

## Front ends

- **CLI**: `aliasmgr uninstall [--retain | --purge-aliases] [--yes]`; exit 0
  also when there is nothing to clean, non-zero only for real errors. A broken
  `config.toml` does not block cleanup: both plan and apply fall back to
  defaults plus the fallback loader candidates. The read-only plan
  (`plan_uninstall_for`, used by GUI/TUI previews) reports a `config_invalid`
  warning; `apply_uninstall_for` (the CLI/apply path) silently uses the same
  defaults and does not add a warning to CLI output.
- **GUI**: `uninstall_preview` returns the read-only plan DTO;
  `UninstallPanel` renders loader targets/states, purge deletions or retained
  data, retained backups/config, warnings/blockers and the target-file
  guarantee, then requires the existing two-step review/confirm flow. Confirm
  is disabled while blockers exist; `uninstall_confirm` calls the shared apply
  and keeps stable `loader_*` error codes.
- **TUI**: `U` from Browse (text input in the editor/search field) opens the
  choose/preview/confirm flow; purge requires a second explicit `y`
  confirmation. Execution runs on the background Jobs worker; the TUI closes
  its SQLite handle first so purge can remove `aliases.db`, and shows a result
  report. Returning to Browse after a purge creates a fresh empty database;
  quitting from the result leaves the root purged. Reload/restart is never
  automatic.

## Headless installer helper (installed GUI binary)

The Windows Tauri bundles contain only the GUI executable; no `externalBin`
CLI sidecar is configured. The installed GUI binary therefore doubles as the
installer helper: a leading `--uninstall` argument is handled before Tauri
starts (no window, WebView or event loop is created) and runs the same shared
core plan/apply. Every other invocation keeps the normal GUI behavior.

```text
aliasmgr-gui.exe --uninstall [--retain | --purge-aliases] [--yes]
                 [--config-dir <PATH>] [--user-profile <PATH>]
                 [--log <PATH> | --log-temp] [--notify-on-failure]
```

- Default mode is retain; `--purge` is accepted as an alias for
  `--purge-aliases`. `--retain` and purge conflict at parse time (exit 2).
  Purge without `--yes` exits 14 and changes nothing (the helper never prompts).
- `--config-dir` overrides `ALIASMGR_CONFIG_DIR` and the platform default
  (`%LOCALAPPDATA%\alias-manager`). `--user-profile` selects the home directory
  used for platform-default Bash/Zsh/PowerShell profile candidates through the
  shared `_with_home` core API, without modifying process-wide environment
  variables; absolute profile overrides in `config.toml` still win, and the
  legacy config-root RC fallback is still visited. Without these flags the
  helper uses the process environment, i.e. the account running it.
- `--log <PATH>` / `--log-temp` write the same machine-readable summary lines
  to a file (the second form uses `%TEMP%\aliasmgr-uninstall.log`). The summary
  contains only mode, status, stable codes and counts - never profile paths,
  target paths, user content, environment values or tokens. Example:
  `event=result mode=retain status=ok loader_blocks_removed=1 profile_backups=1
  files_removed=0 files_retained=6 backups_retained=2 config_retained=true
  targets_untouched=true`.
- `--notify-on-failure` shows a native Windows warning with residual locations
  when cleanup fails; it is only passed by the MSI fragment when the installer
  UI level is interactive.
- Exit codes: `0` success (including nothing to clean), `2` invalid arguments
  (including relative `--config-dir`/`--user-profile`), `6` blocked by
  unsafe/unpaired loader markers, `12` refused environment (SYSTEM profile
  context or an environment-derived relative config root), `13` cleanup failed
  or a profile was unreadable, `14` purge without `--yes`. Other core errors
  keep CLI-style codes (`1` configuration, `4` not found, `7` permission
  denied, `12` unsupported environment).

### Account targeting and safety

- The helper refuses (exit 12) when the effective home or config root has a
  `systemprofile` path component, or when running as `SYSTEM` without an
  explicit `--user-profile`. It also refuses environment-derived relative
  config roots. This prevents an elevated or service-context uninstaller from
  silently cleaning the wrong account or a cwd-relative directory.
- The helper never elevates or switches accounts; it cleans the account whose
  token/environment runs it. Per-user NSIS installs (`installMode` is not
  overridden; Tauri's default is `currentUser`) run the uninstaller as the
  installing user, so the helper sees that user's
  `%LOCALAPPDATA%`/`%USERPROFILE%`. For per-machine installs and MSI:
  same-user UAC consent (the user approving their own elevation) keeps that
  user's environment, so that user's config root and profiles are targeted.
  If the UAC prompt is satisfied by entering a different administrator's
  credentials (credential switch), the elevated uninstaller/helper runs as
  that administrator account: it cleans the administrator's config root and
  profiles (if any) and exits 0, while the original user's loader blocks and
  data remain untouched. To clean an original user's data in that situation,
  run the uninstaller/helper from that user's own session, or pass absolute
  `--config-dir` and `--user-profile` values for that user while running with
  access to their files. When a machine-wide uninstall is executed as SYSTEM
  (for example some enterprise deployment tools) the helper refuses instead
  of guessing, and the installer warns with residual locations. The helper
  never modifies targets, config, backups or other users' files outside the
  selected root/home.

## NSIS `setup.exe` integration

Tauri 2 supports NSIS installer hooks through
`bundle.windows.nsis.installerHooks`; `crates/aliasmgr-gui/src-tauri/installer-hooks.nsh`
implements `NSIS_HOOK_PREUNINSTALL`, which Tauri inserts at the top of
`Section Uninstall` before it deletes the application binary and resources.

- **Interactive uninstall**: Tauri's standard confirmation page runs first.
  Cancelling there never reaches `Section Uninstall`, so no loader or data
  cleanup happens. Before the data prompt or any helper call, the hook invokes
  Tauri's `CheckIfAppIsRunning` macro (guarded by `!ifmacrodef`, with the same
  executable/product arguments as Tauri's template). If the user cancels the
  running-app prompt or a silent kill fails, the uninstaller aborts before any
  cleanup: the app remains installed with its loader blocks and alias data
  untouched. After the app is confirmed not running, the hook shows a Yes/No
  dialog with **Yes (default button) = Keep data / retain** and **No = Delete
  alias data / purge** (Cancel/close maps to retain), explaining that retain
  removes loader blocks but keeps generated files/database/journal/config/
  backups, while purge also deletes the whitelist and keeps backups, config
  and referenced targets. There is no separate cancel-uninstall button in
  this second dialog; the uninstall is already confirmed. The dialog copy is
  English because the bundle does not override Tauri's NSIS language list.
- **Silent/passive**: `/S`, `/P` and `/UPDATE` are parsed from `$CMDLINE`
  directly (the hook does not depend on Tauri's private template variables).
  `/S` and `/P` never prompt and default to retain. `/ALIASMGR_PURGE=1`
  explicitly selects purge (it also skips the prompt in an interactive
  uninstall). `/UPDATE` skips cleanup so updater-driven updates do not remove
  loaders.
- **Invocation**: `nsExec::ExecToLog` runs
  `"$INSTDIR\<main binary>.exe" --uninstall --retain --yes --log-temp` or
  `--purge-aliases --yes`; helper output goes to the NSIS details log and has
  no secrets. The exit code is checked.
- **Missing helper / failure**: if the installed binary is missing, or the
  helper exits non-zero (for example exit 6 for malformed markers, 13 for an
  unreadable profile or write failure, 12 for SYSTEM context), the hook logs
  the exit code and, in interactive mode, shows a warning listing residual
  locations (`%LOCALAPPDATA%\alias-manager`, `aliases.db`, `generated\`,
  `operation.journal`, shell profiles, and the kept `config.toml`/`backups\`/
  target files). It never claims cleanup succeeded; the uninstaller continues
  removing application files. Silent/passive installs use `DetailPrint` only
  and do not show modal dialogs.
- **Upgrade caveat**: Tauri's interactive NSIS upgrade/uninstall-before-install
  flow launches the old uninstaller without `/UPDATE`, so the old hook's
  retain/purge dialog can appear during an upgrade or reinstall. Choosing the
  default Retain keeps data and removes the loader block; re-run Shell setup
  (`aliasmgr doctor` or the GUI/TUI Shell panel) after the upgrade to restore
  the loader. Updater-driven `/UPDATE` runs skip the hook.

## MSI (WiX) integration

Tauri's WiX config has no first-class custom-action or installer-UI hook; it
supports `wix.fragmentPaths` and `wix.componentGroupRefs`.
`crates/aliasmgr-gui/src-tauri/uninstall.wxs` is included that way (an empty
`ComponentGroup` with id `AliasMgrUninstallActions` is referenced from Tauri's
feature so `light.exe` does not drop the otherwise unreferenced fragment). It
defines:

- Public secure property `ALIASMGR_PURGE` with no default value. **Retain is
  the default**; purge is selected with
  `msiexec /x <path-to-AliasManager.msi> ALIASMGR_PURGE=1`.
- Four immediate custom actions (`FileKey="Path"`, `Impersonate="yes"`,
  `Return="ignore"`) scheduled `Before="RemoveFiles"` with conditions
  `(REMOVE = "ALL") AND NOT UPGRADINGPRODUCTCODE`. Retain actions run when
  `ALIASMGR_PURGE` is not `1`; purge actions run when it is `1`. They are
  skipped during major upgrades and on install/repair.
- Interactive UI levels (`UILevel >= 4`) add `--notify-on-failure`; silent and
  basic UI levels omit it so automated uninstalls never block on a message box.
  All invocations pass `--log-temp`.
- Immediate actions in the client execute sequence run with the token and
  environment of the account executing the MSI client, not as the MSI
  service's SYSTEM account. Same-user UAC consent keeps that user's
  environment (that user's config root/profiles are targeted). If the UAC
  prompt is satisfied with a different administrator's credentials, the
  client—and therefore the helper—runs as that administrator account: it
  cleans the administrator's config root/profiles (exiting 0) while the
  original standard user's loader blocks and data remain untouched; run the
  uninstall from the original user's session or use the CLI/GUI/TUI uninstall
  there to clean them. If the uninstall is run as SYSTEM the helper refuses
  with exit 12; because `Return="ignore"` the uninstall still removes
  application files. Interactive runs show the helper's residual warning;
  silent/basic runs leave the failure recorded in the MSI log and
  `%TEMP%\aliasmgr-uninstall.log` only.

**Limitations (intentional, do not prompt on MSI):** Tauri's default WiX UI
(`WixUI_InstallDir`) has no uninstall choice page, and inserting a custom
dialog into its maintenance dialog sequence is not supported by the Tauri
config surface. MSI therefore never prompts for retain/purge: retain is the
default and purge requires the explicit property/command line above. The NSIS
`setup.exe` is the interactive path. Tauri's MSI template is per-machine
(`InstallScope="perMachine"`), while cleanup targets the account whose
token/environment runs the helper (the invoking user under same-user UAC, or
the administrator account if different credentials were entered); other
accounts' data is not touched and must be cleaned from those accounts.

## Package-manager boundary (deb/AppImage)

Linux package-manager `postrm`/uninstall hooks remain non-interactive and do
not guess whether aliases or generated files should be retained. They should
direct the user to run `aliasmgr uninstall` (or the GUI/TUI uninstall flow)
first; no GUI prompt is guaranteed from a package hook. The CLI contract for
such a hook is `aliasmgr uninstall --retain --yes` /
`aliasmgr uninstall --purge-aliases --yes` (plus `--config-dir` for the
original user's root). Linux bundles do not include Windows installer hooks.

## Verification boundary

Automated tests verify plan purity (no writes), retain vs purge, configured/
default/fallback loader candidates, malformed and unreadable profile blockers,
explicit-home override isolation, backups/config/targets kept, whitelist-only
purge, idempotence, failure reports, shared profiles, CLI flags/exit codes,
GUI DTO/render contracts and the TUI flow/render. Installer-specific automated
coverage:

- `crates/aliasmgr-gui/src-tauri/src/headless_uninstall.rs` unit tests (argument
  parsing, exit codes, retain/purge/blocker/runtime/log/no-secret/system-profile
  guard) and `tests/headless_uninstall_cli.rs` spawning the real GUI binary
  against temporary config roots/homes, including child-environment discovery.
- `tests/installer_assets.rs` static contract tests pinning the NSIS hook and
  WiX fragment wiring/invariants.
- `scripts/verify-installer-uninstall.ps1` (PowerShell 5.1 and 7) exercising the
  built helper against isolated temp roots/homes plus static hook checks and an
  optional `makensis` compile-only syntax check.
- Local build verification (Windows 11, 2026-12-16; tauri-cli 2.13.1 with
  tauri 2.12.5, NSIS 3.13, WiX 3.14.1): `cargo tauri build --bundles nsis,msi`
  produced both installers; the generated NSIS script includes
  `installer-hooks.nsh` and inserts `NSIS_HOOK_PREUNINSTALL` before the main
  binary is deleted, and `makensis` compiled it successfully. Decompiling the
  built MSI (`dark.exe`) confirmed the secure `ALIASMGR_PURGE` property, all
  four custom actions chained before `RemoveFiles`, and the
  `REMOVE`/`UPGRADINGPRODUCTCODE`/`UILevel` conditions. Installers were never
  executed on the developer machine; build outputs stay under untracked
  `target/`.

Manual VM acceptance is still required before claiming an installer artifact
end-to-end verified: run the built NSIS `setup.exe` uninstall (retain default,
purge, cancel on the confirmation page, missing/broken helper, malformed
profile, upgrade) and MSI uninstall (per-machine default retain, purge via
`ALIASMGR_PURGE=1`, elevated/same-user and SYSTEM contexts, failure warning),
then confirm loader removal, DB/generated/journal/backup/config/target states
and that a new Shell starts cleanly.
