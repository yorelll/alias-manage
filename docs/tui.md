# TUI

`aliasmgr tui` is the unified interactive terminal front end. One TUI manages
aliases for Bash, Zsh, PowerShell 5.1 and PowerShell 7; there is no per-Shell
TUI and no second database.

```bash
aliasmgr tui
aliasmgr --config-dir /tmp/aliasmgr-demo tui
ALIASMGR_CONFIG_DIR=/tmp/aliasmgr-demo aliasmgr tui
```

The TUI resolves the configuration root exactly like the CLI: `--config-dir`,
then `ALIASMGR_CONFIG_DIR`, then the platform default. It reads and writes the
same `<config-root>/aliases.db` and calls the same core `AliasService`,
`sync::sync_config_dir_collect_io`, `doctor::diagnose`, loader integration and
shell renderers. The CLI, TUI and GUI therefore always agree.

## Build

The `tui` feature is on by default:

```bash
cargo build --release -p aliasmgr-cli                     # CLI + TUI
cargo build --release -p aliasmgr-cli --no-default-features  # minimal CLI only
```

With `--no-default-features`, `aliasmgr tui` prints that TUI support is not
compiled in and exits with code 1. No ratatui/crossterm code is linked.

## Terminal requirements

- Interactive stdin and stdout. In a pipe, CI job, or redirected output,
  `aliasmgr tui` fails immediately with a clear message and exit code 1 instead
  of blocking or emitting escape sequences. That rejection message follows the
  shared language mode read permissively from the config root (Chinese or
  English), matching the CLI's localized error prefix.
- Usable from 80x24. At 120 columns or more the browser shows the alias list
  and the detail pane side by side; 80–119 columns use a single pane where
  `Enter` opens detail, `Tab`/`Shift+Tab` switch focus, and `Esc` goes back.
- Smaller than 80x24 shows "Terminal too small" with the frame size and the
  minimum. While too small every key except `q`/`Ctrl+C` is ignored, any armed
  modal is cleared, and resizing recovers automatically. `q`/`Ctrl+C` quit
  immediately even with an unsaved draft, because no confirmation can be shown.
- No mouse, clipboard, Nerd Font, emoji or true-colour dependency.
- `NO_COLOR` (presence) and `TERM=dumb` disable colour; `TERM=dumb` and
  `ALIASMGR_TUI_ASCII=1` use plain borders, ASCII key-bar separators (`|`, `-`)
  and `...` instead of `…`. Key shortcuts stay bold even without colour and
  every label remains readable text; destructive delete carries `(!)` text.
- Status is never colour-only: `[on]`, `[off]`, `[ok]`, `[warn]`, `[error]`,
  `[x]`, `[ ]` and `!` carry the meaning.
- Ctrl+C is handled as a key (raw mode disables the signal) and asks before
  discarding an unsaved editor draft.

## Keys

### Browse

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | move selection |
| `PageUp` / `PageDown` | page |
| `Home` / `End`, `g` / `G` | first / last |
| `Enter` | detail (narrow) or focus detail (wide) |
| `Tab` / `Shift+Tab` | list/detail focus |
| `/` | search; printable keys go to the query |
| `F` | toggle fuzzy search |
| `n` | new alias |
| `e` | edit selected alias |
| `r` | rename (confirmation modal) |
| `Space` | enable / disable |
| `d` | delete (confirmation modal) |
| `s` | sync in the background |
| `p` | per-alias preview (`f` switches to the whole-file fallback) |
| `D` | Doctor |
| `t` | tag facet / filter (all tags with counts, multi-select) |
| `o` / `O` | cycle sort field (name, updated_at, created_at, target_type, enabled) / toggle descending |
| `v` | toggle multi-select mode (`Space` mark, `a` all visible, bulk actions) |
| `R` | manual refresh; reports external changes |
| `Esc` | clear applied search/tag/sort filters; from detail focus it returns to the list and clears them in one press |
| `I` | import aliases from JSON/TOML |
| `X` | export all aliases to JSON/TOML |
| `S` | edit shared `config.toml` settings |
| `U` | uninstall: choose retain (default) / purge, review the read-only impact preview, confirm |
| `L` | toggle interface language (en/zh), repaint, and persist the shared mode |
| `?` | help |
| `q` / `Ctrl+C` | quit |

While the search field is active, letters such as `q`, `s`, `d` and `/` are
text, not shortcuts. `Enter` applies the filter. `Esc` clears applied search, tag, sort and fuzzy filters and restores the full
list; from detail focus a single `Esc` returns to the list and clears them too.

### Tags and sorting

`t` opens the tag facet. It lists every tag in the shared database with its
count from core `AliasService::tag_counts` (`git (3)`), plus any active tag
whose last record disappeared (count 0) so it can be cleared. `j`/`k` or
`Up`/`Down` move, `Space` (or `x`) toggles the tag under the cursor, `c` clears
all checks, `Enter` applies, and `Esc` cancels without changing the active
filter. Selected tags use AND semantics, matching the CLI's repeated `--tag a
--tag b`: an alias must carry every active tag. The header filter summary shows
active tags with their counts (`tags: git(2),work(1)`), the search text and the
sort indicator; `Esc` in Browse clears search, tags, sort and fuzzy together.

`o` cycles all core sort fields — `name`, `updated_at`, `created_at`,
`target_type`, `enabled` — without resetting the chosen direction, and `O`
toggles ascending/descending. The current field and direction are always
visible in the header (`sort: updated_at desc`). Ordering and tie-breaks come
from core `search`/`SearchQuery` (field/direction, then name ascending, then
updated_at descending), never from a TUI reimplementation. With a non-empty
search query, relevance remains the primary order and the selected sort orders
equal-score matches, so search, tag filters and sorting combine
deterministically (the CLI/GUI `find` default name-ascending sort matches the
core tie-break).

### Bulk operations

`v` enters multi-select mode on the browser (`Space` marks/unmarks the current
row, `a` selects all currently visible rows, `Esc` or `v` exits and clears the
marks). Marked rows show `[x]` in the list; the selected count is shown in the
header and footer. Selection survives refresh for ids that still exist;
records deleted externally are pruned on reload.

| Key | Action |
|---|---|
| `Space` | mark / unmark the current row |
| `a` | select all visible rows |
| `e` | enable marked aliases |
| `u` | disable marked aliases |
| `d` | delete marked aliases `(!)` after confirmation |
| `t` | add tags to marked aliases (comma-separated input) |
| `T` | remove tags from marked aliases (comma-separated input) |
| `Esc` / `v` | exit multi-select and clear marks |

Everything goes through the shared core bulk APIs (`AliasService::bulk_*`),
which apply the same validation, checksum and revision guards as single-item
operations and never overwrite a stale record silently. Enable/disable skips
rows already in the requested state; tag add/remove trims, drops blanks and
dedupes input through core `normalize_tags` and skips no-op changes. Delete
opens a confirmation listing the selected count, per-alias shells and tombstone
revisions, affected shells and an explicit statement that target executable or
files are NOT deleted; `y` confirms, `n`/`Esc` cancels and keeps the
selection. Tag input shows the normalized preview and rejects an empty submit;
`Esc` cancels and keeps marks. `Enter` applies the tag change.

Per-item outcomes (updated / skipped / conflict / not found / error) are shown
on a scrollable Bulk results screen with a summary; a partial failure is
allowed and does not roll back items that already succeeded. Stale revisions
and records deleted in another front end are reported as conflicts/not found
with old values preserved. After a bulk write, one background auto-sync runs
for the affected shells of successfully changed items when `runtime.auto_sync`
is enabled (subject to the same busy-job refusal as single writes); on the Bulk
results screen the result line and status report whether sync started, was off,
finished with failures, or errored, and `s` runs a sync/retry whenever that
line tells the user to press `s`. The Sync results screen also accepts `s`
(retries only failed shells when the report has failures, otherwise starts a
sync); `r` remains the explicit retry-failed shortcut. Single-
item Browse keys remain unchanged outside multi-select mode, and the footer
switches to the selection context while it is active. The CLI and GUI do not
yet expose bulk commands/UI; the shared core APIs are ready for them.

### Edit

| Key | Action |
|---|---|
| `Tab` / `Shift+Tab` | next / previous field |
| `Ctrl+S` | save |
| `Esc` | cancel (asks when dirty) |
| `Up` / `Down`, `j` / `k` | move inside the focused list |
| `a` | add a fixed arg / tag / environment entry / restriction path |
| `d` | delete the focused row |
| `J` / `K` | move the focused row down / up |
| `Enter` | edit the focused row |
| `Space` | toggle pass-args, shell, path mode, restriction mode |
| `Left` / `Right` | change target type or restriction mode |
| `F3` | show / hide advanced fields |

Printing any character in a text field only types it. This includes `R`:
manual refresh is only the Browse `R`; typing `R` in a text field inserts text.
`Ctrl+S` is the only save shortcut, and a save already in progress refuses a
second submit.

### Preview / Doctor / Help / Sync results / Bulk results

| Key | Action |
|---|---|
| `j` / `k`, `PageUp` / `PageDown`, `Home` / `End` | scroll |
| `Tab` / `[` `]` | switch preview shell |
| `f` | preview mode: per-alias definition / whole shell file |
| `s` | sync (Doctor); retry failed shells / sync (Sync results, Bulk results) |
| `r` | rescan (Doctor); retry only failed shells (Sync results) |
| `Esc` | back to the browser |
| `q` | quit |

### Shell setup / startup notice / settings panel

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | move between shells |
| `Space` | select / deselect a shell (or toggle a settings value) |
| `Enter` | preview the selected set (setup) / open the settings shell panel |
| `e` | edit executable and profile/RC paths for the current shell |
| `c` | preview platform defaults (clears stored path overrides on apply) |
| `r` | rescan detected shells |
| `d` | disable (settings panel) / disable or dismiss (startup notice) |
| `i` | ignore a startup notice for this session |
| `y` / `n` | apply / cancel the previewed set |
| `q` / `Esc` | skip first-run, close the panel, or close the notice |

First-run `q` persists an empty `shells.enabled`; later launches never show the
full wizard again. Startup notices are one-time and dismissible; `Esc` closes
them for the session without changing configuration.

## Import and export

`I` opens an import flow: enter a path, `Enter` previews, `y` confirms and
`Esc` cancels. Extension `.toml` selects TOML; anything else selects JSON,
matching the CLI. The preview reports imported/skipped/unsupported/warnings
without opening for writes or creating the database. `c` cycles the core
conflict strategy (Ask default, Skip, Overwrite, Rename). Ask and Skip skip
conflicts; Overwrite updates exact-name rows in place only when the same id
existed at preview time (rows created or replaced in between are skipped),
while PowerShell case-fold conflicts that need manual resolution are skipped
with a warning.
On confirmation the file is read once and its SHA-256 is computed over the
same bytes that are parsed; the fingerprint is checked against the preview
before reading, against the read bytes, and again before the database is
opened for the transaction (a changed file must be previewed again, and is
refused without creating an empty database). The records are re-evaluated
against the current database, and accepted records are persisted in one
transaction (`import_aliases_atomic` / `insert_aliases_atomic`). Sensitive
environment keys are removed by core before preview, persistence or display.

`X` exports all aliases in the shared database. The format is chosen by
extension, a path that already exists requires `y` overwrite confirmation, and
sensitive environment values are omitted by core. Export files are written via
a temporary file in the same directory and renamed over the target, so a failed
write leaves the previous file intact; directory targets are rejected. Read/parse/write work runs on
the existing background job worker; preview and export never hold the sync
lock. Missing files, invalid JSON/TOML, unsupported `format_version`, missing
parent directories and permission errors are reported as actionable status
messages.

## Uninstall

`U` in Browse opens the shared retain/purge uninstall flow (`aliasmgr-core::uninstall`
plan/apply; the TUI does not implement its own marker, path, backup or purge
logic). `U` is only a Browse shortcut: while the editor, search field or any
other text input is active it is typed as text.

1. **Choose mode** (`Retain (default)` is preselected): `r` selects retain, `p`
   selects purge, `Left/Right`/`Tab`/`Space` toggle, `Enter` continues and
   `Esc` cancels back to Browse. The screen already shows the read-only impact
   preview for the selected mode: every resolved loader target with its state
   (`missing` / `present` / `shared` / `unsafe` / `unreadable`), whether a
   backup will be created before rewriting (`<profile parent>/backups/rc`,
   effective keep `backups.rc_keep.max(1)`), the managed data files retained
   (retain) or listed for deletion (purge: generated files, `aliases.db`,
   `operation.journal`), retained config-root backup directories and
   `config.toml`, and the explicit statement that referenced target files are
   never deleted or modified. Shared profiles are allowed with a warning; one
   managed block is removed for every shell using the file. An
   invalid/unreadable `config.toml` is also shown under **Warnings** and does
   not block: the plan uses default paths plus the config-root fallback
   candidates (matching `plan_uninstall_for`), and apply keeps the same
   fallback semantics.
2. **Confirm**: the same preview is shown with an explicit prompt. Retain
   starts on `y`/`Enter`; purge's first `y` only advances to a **second final
   confirmation** screen and purge starts only on a second `y` (`Enter` does
   nothing on that step). `n`/`Esc` cancels without writing. `j`/`k`,
   `PgUp`/`PgDn`, `Home` scroll the preview.
3. **Blocked**: an unpaired, duplicated or out-of-order marker
   (`loader_unsafe`) or an unreadable profile (`loader_unreadable`/
   `loader_permission`/`loader_io`) is rendered with its reason. `Enter`/`y`
   refuse and no loader block, backup, database or file is touched; fix the
   profile by hand (or run `aliasmgr doctor`) first.
4. **Running**: the confirmed uninstall runs on the existing background `Jobs`
   worker under the same one-job-at-a-time rule (a busy job refuses to start
   with a visible error). The TUI releases its SQLite handle before the worker
   starts (replacing it with an in-memory placeholder) so purge can remove
   `aliases.db` and its WAL on every platform and close/checkpoint cleanly; the
   UI keeps repainting while the job runs.
5. **Result**: reports removed loader blocks, conditional backups created,
   deleted files (purge) or retained files (retain), runtime errors (for
   example a profile that changed to malformed markers after planning) with
   paths, and that targets/config/backups were not deleted. `Esc`/`Enter`
   returns to Browse and refreshes state; `q` quits. Reload/restart is never
   automatic. After a successful purge, quitting from the result screen leaves
   the configuration root purged; returning to Browse creates a fresh empty
   `aliases.db` so the interactive session stays usable (the status line says
   so).

The footer shows the current phase's keys (`r retain`, `p purge`, `Enter
preview`, `Esc cancel`; `y confirm uninstall (!)` / `y continue to purge (!)` /
`y confirm purge (!)`, `n/Esc cancel`, `j/k scroll`; a busy note while
running; result keys). The screen is localized in both `en` and `zh`, uses the
same ASCII/`NO_COLOR` text markers as the rest of the TUI, and is tested at
80x24 and 120x40. Windows NSIS/MSI installer hooks (R2.5) call the same core
uninstall through the installed GUI binary's headless `--uninstall` helper;
they are outside the TUI; see `docs/uninstall.md`.

## Settings

`S` edits the shared `config.toml` loaded through `AppPaths`: default shell,
language, `allow_relative_paths`, `runtime.auto_sync`,
`backups.rc_keep`/`generated_keep`/`db_keep` and `logs.keep_files`. Fields are
validated with the shared `AppConfig::validate` rules and numeric bounds before
anything is written; invalid values keep the draft and show a field error.
`Ctrl+S` re-reads `config.toml` first, applies only the fields this screen
edits, then writes via a temporary file and rename, preserving shell path
overrides, unknown top-level keys and external edits to other fields. A failed
write leaves the previous config intact. The last field, `shells.enabled`,
opens the shell integration panel described below (save or discard settings
first, so the panel never works from a stale draft).
Backup/log retention applies to future rotations. The config directory is
fixed at startup and shown read-only; change it with `ALIASMGR_CONFIG_DIR` or
`--config-dir` before launching. The language field edits the shared `runtime.language`
mode (default `en`, values `en`/`zh`). Changing it in this screen switches the
whole TUI immediately, repaints, and writes the shared `config.toml` right away
through core validation, preserving shell overrides, unknown top-level keys
and external edits to other fields; the loaded/original draft value is updated
so a later Cancel does not silently revert a persisted language. A failed write
keeps the previous language and field value and reports the error. `L` in the
browser toggles between `en` and `zh` with the same persistent behavior.
`runtime.default_shell` is saved to shared config but is not currently consumed
by the CLI or TUI. Unknown keys nested inside known config tables are not
preserved; top-level unknown keys are.

## First-run Shell integration

The TUI, GUI and CLI share `shell_setup` in `aliasmgr-core`; the TUI never
implements its own loader, marker or sync rules. On a brand-new configuration
(no `config.toml`, empty `shells.enabled`) the TUI opens the setup screen with
all four supported shells. Detection is read-only and runs in a background
thread (`PATH`, known Windows install locations, `shells.executables`
overrides); a slow version probe never blocks the frame.

Each row shows detected/not detected, executable path, version, WSL state,
enabled intent, loader status and profile target. `Space` selects, `Enter`
previews, `r` rescans and `q` skips. Detection alone never checks or enables a
shell; the default selection is persisted intent or an already valid loader.

- Detected + selected: `Enter` previews the exact profile/RC path and marked
  block. Nothing is written until `y`. Confirming persists `shells.enabled`,
  installs only the missing/mismatched loader block, syncs that shell once and
  shows the reload command. The current terminal still has to run that command.
- Not detected + selected: `Enter` offers three choices: install the Shell and
  add it to `PATH` then restart; enter an absolute executable and profile/RC
  path (leading `~/` expands, default profile prefilled); or cancel.
- WSL launcher: it is never treated as a native integration target. The TUI
  asks for a native Windows executable (for example Git Bash) and an absolute
  profile path, or tells the user to run `aliasmgr doctor` inside the WSL
  distribution. It never writes a Windows profile for a WSL home.
- Skip (`q`) persists an empty `shells.enabled` and returns to the browser.
  Later launches show only a compact "not configured" status, never the full
  wizard again. Add/edit remains strictly blocked until a target shell is
  enabled (see preflight).
- Apply reports every shell separately. A failed executable/loader/sync step is
  not reported as ready; the failed path overrides are kept, any key returns to
  the list for a retry, and `q` returns with the failure visible. A config write
  failure on skip is reported instead of claiming success.

Detection is best effort: Store/portable installs, changed `PATH`, shells
installed after launch and WSL can be missed. Manual executable and profile
paths are always available, and a configured but missing path is authoritative
(no silent fallback to another installation).

## Startup checks (later launches)

Every later startup scans the four shells in the background and shows a
non-blocking notice modal only when action is needed:

- An enabled shell whose executable disappeared or whose loader block is
  missing/unavailable/invalid: `Enter` opens the repair preview, `i` ignores it
  for this session, `d` persists `enabled=false` (the loader block is left for
  the settings shell panel `u` or `aliasmgr shell uninstall`).
- A newly detected, non-WSL shell that is not enabled and was not dismissed:
  `Enter` opens the setup preview, `d` records the current executable in
  `shells.seen` (persisted), so it is not offered again; a reinstall at a
  different path prompts once more.
- `Esc` closes the notice for the session. Nothing blocks the main browser.

If every enabled loader is valid and no new shell is detected, startup is
silent (or shows the compact "not configured" status when nothing is enabled).

## Shell integration panel

The settings screen's shell entry opens the same setup state machine used by
first-run and repair, with these additions:

- `Space` selects, `Enter` previews/applies, `e` edits executable and profile
  paths, `c` previews platform defaults (clears stored overrides via the core
  `CLEAR_OVERRIDE` sentinel; persisted only after `y`), `r` rescans, and `d`
  disables the selected shell immediately (persisted; loader block retained).
  An explicit deselect/disable is never re-added by a rescan or by the presence
  of a leftover valid loader.
- `i` (install/repair loader) and `u` (remove loader) act on the selected shell
  through the shared core `shell_setup::plan_loader_action` /
  `apply_loader_action`. Neither key writes anything immediately: each opens an
  impact confirmation modal showing the target profile/RC path, the current
  loader state (missing / valid / stale / other config root / unreadable /
  unsafe / unavailable / error), the profile change (write, replace/relocate,
  remove or none), the enabled-intent change, the backup directory and
  effective retention `backups.rc_keep.max(1)` (a fresh backup is always kept,
  so `rc_keep=0` displays 1; or that no backup is needed), the shared-profile caveat
  when another shell resolves to the same path, the block to write or the
  current block to remove/replace, and that the alias database, generated files
  and target files are never modified or deleted. `y` confirms exactly this
  single-shell action; `n`/`Esc` cancels without touching the profile or
  config. `Up`/`Down` scroll the preview.
- Loader action ordering matches the CLI: install/repair writes the marked
  block first and enables the shell only after success; remove deletes only the
  marked block (other profile content, backups, the database, generated files
  and target files stay) and disables the shell only after success (recording
  `shells.seen` when the shell is detected, like `shell disable`). A failure
  leaves `shells.enabled` unchanged and the profile error visible; if the
  profile write/removal succeeded but saving config failed, the block change is
  already applied while intent stays unchanged. The result view reports the
  block change, intent change, backup path when one was created and (for TUI
  install/repair) the reload command, refreshes rows/plans and returns to
  Settings on the next key. Repeating an action is idempotent.
- WSL launcher rows, unpaired/duplicated markers, unreadable profiles, missing
  profile targets and invalid profile overrides are refused before any modal
  opens, with a localized explanation (run `aliasmgr doctor` inside the WSL
  distribution, fix markers/profile path, or configure a profile override).
  Shared profiles are allowed with the caveat that one loader block can source
  only one generated file (same-file detection resolves path spellings,
  symlinks and Windows ASCII case). `i`/`u` always plan against the current
  shared config with a fresh detection pass, matching what apply will use, so a
  stale cached row never produces a misleading preview; path-editor drafts are
  not clobbered by a loader action.
- Loader status and target path are shown per shell. Applying is idempotent and
  does not rewrite a matching block.
- The panel re-reads the shared config whenever it rescans or builds a preview,
  so an enable/path change made by the CLI or GUI while it is open is reflected
  before writing.
- Closing the panel restores the settings screen; an unsaved settings draft is
  never discarded by opening the panel.

## Add/edit preflight

The editor's shell checkboxes show `[enabled]`, `[disabled]`,
`[not installed]`, `[loader invalid]` or `[wsl: integrate inside WSL]`. These
labels are display state; save runs the shared strict check
`shell_setup::shell_readiness_problems`.

When a target shell is disabled or its loader cannot be verified, `Ctrl+S`
blocks the save, keeps the editor and its draft, and shows each problem. `e`
or `Enter` opens the same setup screen with the problem shells preselected;
`Esc` keeps the draft without saving. There is no TUI equivalent of the CLI
`--allow-missing-loader`: the TUI never silently saves an alias that would not
load. Imported records that reference `fish`/`posix_sh` are ignored by the
preflight, exactly like the other front ends.

## Automatic sync after writes

Successful create/update/delete/rename/enable-disable in the TUI starts one
background sync of the affected shells when `runtime.auto_sync` is true
(default). Updates sync the union of old and new target shells; delete,
rename and enable/disable sync the record's shells. A confirmed import syncs
every referenced shell once after the transaction; import preview never syncs.
The manual `s` action remains available as retry/repair.

The write is committed before sync starts. Auto-sync runs on the existing Jobs
worker and holds the shared core sync lock, so the UI stays responsive and no
second sync is started while one is running. Results show per-shell status,
generated path, loader state and reload command; a missing loader is called
out because a new terminal will not load the generated file. A sync failure
never rolls back the database and is reported explicitly. Reload is never
executed automatically.

Both front ends share the same `config.toml`, database and `shells.enabled`
intent, so a shell enabled in the GUI is immediately visible to the TUI and
vice versa.

## Interaction details

- The footer is a grouped key bar: navigation (`Up/Down`, `Enter`, `/`),
  edit/actions (`n` new, `e` edit, `r` rename, `Space` on/off, `d` delete),
  sync/view (`s` sync, `p` preview, `D` doctor), configuration (`I` import,
  `X` export, `S` settings, `U` uninstall, `L` lang, `R` refresh) and help/quit (`?` help,
  `q` quit). Shortcuts render in the primary accent + bold and labels in a
  neutral/dim style, so they remain distinguishable without colour. A dim `│`
  separates groups only; hints inside a group use `·` (or spaces), never a
  vertical bar between every command. The destructive delete hint is rendered
  as `delete (!)` with warning styling and `!` text; confirmations use explicit
  destructive wording. The same styled key-bar renderer is used by modals, the
  settings screen, Import/Export and the Shell setup screen (standalone
  `doctor` and embedded).
- The key bar adapts to width. Hints wrap as whole tokens (never a truncated
  `d ...` or `…`); at 80x24 the lowest-priority group is dropped whole in both
  languages (for Browse, the configuration group including `I`/`X`/`S`/`L`/`R`)
  so navigation, edit/actions, sync/view (`s`/`p`/`D`) and help/quit (`?`/`q`)
  all stay visible in at most two key lines, while 120x40 shows every group.
  The status line remains visible at both 80x24 and 120x40.
- `ALIASMGR_TUI_ASCII=1` (or `TERM=dumb`) uses `+ - |` borders and replaces the
  group/item separators with `|` and `-`; `...` replaces `…`. It changes glyphs
  only and does not disable colour; combine it with `NO_COLOR` or `TERM=dumb`
  for monochrome ASCII output. In ASCII + `NO_COLOR` mode keys are still bold
  and separators/casing/`!` carry the meaning.
- Focus is marked in text: the header shows `focus: list/detail/field X/modal`,
  pane titles carry `[focus]`, the editor marks the selected field with `>`,
  and modal titles start with `[modal]`.
- The list title shows `selected/total`; preview and Doctor titles show the
  visible row range and total, and Doctor prefixes its selection with `sel` so
  `sel 1/8` is distinct from `rows 13-30/30`.
- The header shows `refreshed Ns ago`; `R` re-reads the database and reports
  whether external CLI/GUI changes were applied.
- Rename validates the name live with the core rules (syntax, PowerShell
  reserved names, duplicates and case-fold conflicts) and refuses Enter while
  invalid. Renaming to the unchanged name reports a no-op and does not bump the
  revision.
- Delete confirmation lists affected Shells, tombstone revision, and states that
  target executable/files are not deleted.
- Conflict modals show a field-by-field stored -> external diff (environment
  values masked) while retaining reload/discard/explicit-overwrite choices.
- After a partial sync, `r` on the Sync results screen retries only the failed
  Shells; successful files are not rewritten.

## Target type semantics

Target type is classification and validation metadata. Only two types change
runtime behaviour:

- `batch` adds the Batch/CMD metacharacter check.
- `change_directory` changes directory instead of running the executable.

`native_executable`, `python_script`, `powershell_script`, `shell_script`,
`java_jar` and `cmdlet` all run `executable` directly. No interpreter is
inserted. To run `python test.py`, set `executable=python` and a fixed argument
`test.py`; do not put `python test.py` in the executable. The detail pane and
the editor's argv preview show this expansion.

`RawShellCommand` is not offered and remains rejected by validation.

## Structured arguments

Fixed arguments are a list of argv elements, one per row:

- spaces, single and double quotes and backslashes are literal characters;
- an empty string is a real element, shown as `(empty string)`;
- CJK and other Unicode text is preserved;
- `{{args}}` inserts user arguments at that position exactly once;
- `{{{{args}}}}` renders the literal text `{{args}}`;
- nothing is split, joined, re-quoted, `eval`-ed or passed through
  `Invoke-Expression`.

The editor's argv preview lists one element per line (with placeholders for
user arguments), so an element boundary is never ambiguous. Validation uses the
core `validate_alias`; the TUI does not keep a second rule set.

## Status layers

The detail pane separates four independent facts:

1. **DB** – the record was saved and its revision.
2. **Generated** – the shell's file is compared with a freshly rendered
   expected body and its embedded checksum, not just with revision counters.
   It reports up to date, stale content/checksum mismatch, missing, unreadable,
   render failure, last-sync failure, or not synced yet. The header uses the
   same per-shell verdict, so it always agrees with the detail pane; a checked
   edit or delete that does not advance the global derived revision is still
   detected.
3. **Loader** – the marked loader block is installed in the Shell profile
   (including shared-profile and unsupported-platform cases).
4. **Current shell** – always "unknown". The TUI cannot inspect or reload the
   shell that launched it.

Saving writes the database and, when `runtime.auto_sync` is true, starts one
background sync of the affected shells (see "Automatic sync after writes").
With auto-sync disabled the status says to press `s`. Sync runs in a background
thread, reports a result per Shell (status, generated path, loader state,
errors), and then says the reload command still has to be run manually.
Reload is never automatic: the TUI never sources the generated file, starts a
shell, changes ExecutionPolicy, or writes outside the marked loader block.

## Preview and secrets

Environment values are masked as `***` in the editor list and detail pane.
They are only visible while the user explicitly edits that one value. A
preview replaces every environment value with `***` before the core renderer
runs, so previews, errors and logs cannot leak a value. Environment keys remain
visible. The preview is read-only.

By default the preview renders only the selected alias's definition through the
same Shell adapter used by sync (`f` switches to the whole generated file as an
explicit fallback). The per-alias preview needs at least four content rows; the
80x24 frame minimum guarantees this, and smaller frames use the too-small
guard. An unrelated alias with a missing target therefore cannot
break the default preview. The whole-file fallback can report
`preview unavailable: target is missing: /srv/missing-tool` for another alias;
that is expected for that mode. The title labels the active mode and its row
position.

## Conflicts and external edits

The TUI re-reads the database on refresh and detects writes from the CLI/GUI.
Opening a stored record captures its revision. Save is revision-checked in the
database update (`UPDATE ... WHERE id = ? AND revision = ?`):

- an unchanged revision saves;
- a changed record shows a conflict modal with **reload latest**, **discard
  draft**, or **explicit overwrite**; nothing is overwritten silently;
- a record deleted in another front end shows a deletion modal with **discard
  draft** or **recreate from this draft**;
- delete, rename and enable/disable use the same checked path, and the rename
  modal stays bound to the record it was opened on even if the list refreshes;
- an external change while editing keeps the local draft and warns that saving
  will ask before overwriting.

A rename performed in the editor retires the old name for the bound shells, so
the next sync emits the cleanup block, matching `aliasmgr rename`.

## Doctor

`D` runs the shared read-only diagnostics and lists findings with severity,
Shell, stable code, message, action and detail. Findings are localized in the
TUI by their stable `code` in both language packs (en/zh) with the core message
and action kept only as a fallback for an unknown code, so the English TUI
never shows raw Chinese core findings; core/CLI behavior is unchanged. The two
`stale` remedies are pinned by `aliasmgr_core::doctor::STALE_ACTION_SYNC` and
`STALE_ACTION_MANUAL`, the documented cross-crate contract used by the TUI
localizer (an unknown future remedy falls back to the raw core text). `s`
starts a sync (the actionable fix for stale/missing generated files); `r`
rescans. To enable a Shell or install/repair/remove a loader with an impact
preview and confirmation, use the first-run/settings shell panel (`i`/`u`);
the CLI `aliasmgr shell install`/`shell uninstall` commands remain available
with the same ordering and semantics.

A leftover generated file with no alias or tombstone, and a `shell_state`-only
shell, are not targeted by `sync`. They therefore never keep the header at
"sync: needed"; Doctor reports them with manual-removal guidance instead.
Deleting the orphan file (or creating an alias for that Shell) is the documented
remedy, and the finding disappears after it.

## Not implemented in the TUI (Phase 5 remainder)

- Linux package-manager `postrm` integration (`deb`/`AppImage`; non-interactive guidance only; Windows NSIS/MSI hooks are implemented, see `docs/uninstall.md`).
- Mouse and clipboard integration (deliberately out of scope).
- Search-field selection beyond "all fields" (name/target/description/tags/
  shells/target type); tag filtering and sorting are available.
- OR tag filters: tag facets combine with AND semantics only, matching the
  CLI. Bulk operations (enable/disable/delete/add tag/remove tag) exist in the
  TUI only through the shared core bulk APIs; the CLI and GUI do not expose
  bulk commands or controls yet.

## Language and localization

The TUI has complete English and Chinese packs in a single central table
(`crates/aliasmgr-tui/src/i18n.rs`); all user-visible TUI strings—headers,
screen/list/detail labels, status messages, errors, modals, help lines, key
bars, Settings, Import/Export, Shell setup, Sync/Doctor/Preview reports,
target-type labels, empty/too-small states and loader/sync messages—are keyed
there. Language packs are frontend-owned: the TUI pack may differ in wording
from the CLI or GUI packs, but the mode is the same shared
`runtime.language` field in `config.toml` (default `en`; legacy configs without
the field load as `en`; unsupported persisted values normalize to `en`).

- Startup reads `runtime.language` from the shared config root.
- `L` in Browse or changing the Settings language field switches immediately,
  repaints, and atomically persists the shared value without writing
  environment variables or the registry. A failed write keeps the previous
  language and reports the error; once persisted, Cancel in Settings does not
  revert it.
- External changes made by the CLI (`aliasmgr language`) or GUI are picked up
  on manual refresh `R`, when opening Settings (config reload), or on the next
  TUI startup; an already-open TUI is not pushed a repaint while idle. `R`
  reports the language update together with database refresh status.
- Doctor findings are localized by stable code in both packs with fallback to
  core messages/actions for unknown codes. Technical payload details (paths,
  core validation/sync/I/O error text) remain in their source language.
- CJK width/truncation behavior is unchanged: all layout uses display-cell
  widths, the minimum 80x24 frame is preserved in both languages, and footer
  lines never split a wide character or truncate a hint mid-token.

## Manual platforms

Automated tests use ratatui `TestBackend`; they prove rendering and state
transitions, not a real terminal. Real-terminal acceptance is still required on
Windows PowerShell 5.1, PowerShell 7 (Windows Terminal), Linux Bash and Zsh:
alternate-screen/raw-mode restoration, resize, Ctrl+C, CJK fonts, colour
fallback, and exit cleanup. This change was built and tested on Windows only;
Linux terminal behaviour is unverified.
