# Uninstall

`aliasmgr uninstall` removes Alias Manager's marked loader blocks and optionally
its managed data. The CLI, GUI and TUI all use the same shared core plan/apply
(`aliasmgr_core::uninstall::{plan_uninstall, apply_uninstall}` and their
`_for` variants); no front end duplicates marker, path, backup or purge logic.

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

## Package-manager boundary

Package-manager `postrm`/uninstall hooks are non-interactive and must not guess
whether aliases or generated files should be retained. They should direct the
user to run `aliasmgr uninstall` first; no GUI prompt is guaranteed from a
package hook. The CLI contract for a future installer is
`aliasmgr uninstall --retain --yes` / `aliasmgr uninstall --purge-aliases
--yes` (plus `--config-dir` for the original user's root).

Installer integration (NSIS `setup.exe` / MSI custom actions) is **not
implemented** yet: this is the R2.5 boundary. Package-manager uninstall still
removes only application files and does not call the core uninstall logic.

## Verification boundary

Automated tests verify plan purity (no writes), retain vs purge, configured/
default/fallback loader candidates, malformed and unreadable profile blockers,
backups/config/targets kept, whitelist-only purge, idempotence, failure
reports, shared profiles, CLI flags/exit codes, GUI DTO/render contracts and
the TUI flow/render. Manual machine acceptance is still required for a user's
real profile, symlinked RC/Profile files, package-manager hooks, and Windows
installer behavior.
