import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import type { ShellStatus } from "./lib.ts";
import {
  CLEAR_OVERRIDE,
  autoSyncNotice,
  defaultWizardSelection,
  loaderActionErrorMessage,
  loaderActionOutcomeLines,
  loaderBlockChangeLabel,
  loaderBlockedText,
  loaderBlockStateLabel,
  loaderBackupNotice,
  loaderEnabledIntentLabel,
  loaderSharedCaveat,
  normalizeAliasPreflight,
  normalizeAutoSync,
  normalizeDeleteAliasResult,
  normalizeLoaderActionOutcome,
  normalizeLoaderActionPlan,
  normalizeSaveAliasResult,
  normalizeShellSetupOutcome,
  normalizeShellSetupPlan,
  normalizeShellStartupState,
  normalizeShellStatuses,
  normalizeSyncRun,
  preflightMessage,
  preflightProblemText,
  setupErrorMessage,
  setupOutcomeFailed,
  shellDismissDetectedArgs,
  shellEnableArgs,
  shellLoaderActionArgs,
  shellLoaderLabel,
  shellOptionState,
  shellOptionStateLabel,
  shellSetShellEnabledArgs,
  shellSetupArgs,
  shellSetupOutcomeLines,
  shellSourceLabel,
  wizardReadiness,
} from "./lib.ts";
import { t, translationIssues, translationKeys } from "./i18n.ts";

function status(overrides: Partial<ShellStatus> = {}): ShellStatus {
  return {
    shell: "bash",
    detected: true,
    executable: "/bin/bash",
    source: "path",
    version: "5.2",
    wsl: false,
    enabled: false,
    loader_status: "missing",
    loader_target: "/home/me/.bashrc",
    loader_error: null,
    loader_error_code: null,
    action: "install_loader",
    ...overrides,
  };
}

function syncRun(results: Array<Record<string, unknown>> = [], revision = 3) {
  return normalizeSyncRun({
    revision,
    failed: results.some((result) => result.status === "failed"),
    results,
  });
}

test("shell status normalization keeps the four supported shells in canonical order", () => {
  const rows = normalizeShellStatuses([
    { shell: "powershell7", detected: true, enabled: true, loader_status: "installed", action: "enable" },
    { shell: "zsh", detected: false, loader_status: "unavailable" },
    { shell: "bash", detected: true, loader_status: "missing" },
    { shell: "fish", detected: true },
  ]);
  assert.deepEqual(rows.map((row) => row.shell), ["bash", "zsh", "powershell7"]);
  assert.equal(normalizeShellStatuses(null).length, 0);
  assert.equal(normalizeShellStatuses([null, 5, {}]).length, 0);
  const bash = rows[0];
  assert.equal(bash.detected, true);
  assert.equal(bash.loader_target, null);
  assert.equal(bash.source, "not_found");
  assert.equal(bash.action, "needs_path");
});

test("startup state derives invalid and new shells from the rows when flags are absent", () => {
  const state = normalizeShellStartupState({
    first_run: false,
    auto_sync: false,
    shells: [
      { shell: "bash", detected: true, enabled: true, loader_status: "missing" },
      { shell: "zsh", detected: true, enabled: false, loader_status: "missing" },
      { shell: "powershell7", detected: true, enabled: false, wsl: false, loader_status: "missing" },
      { shell: "powershell5", detected: false, enabled: false, loader_status: "missing" },
    ],
  });
  assert.equal(state.firstRun, false);
  assert.equal(state.autoSync, false);
  assert.deepEqual(state.invalidEnabled, ["bash"]);
  assert.deepEqual(state.newlyDetected, ["zsh", "powershell7"]);
  const defaults = normalizeShellStartupState(null);
  assert.equal(defaults.firstRun, false);
  assert.equal(defaults.autoSync, true);
  assert.deepEqual(defaults.shells, []);
  const undetected = normalizeShellStartupState({
    shells: [{ shell: "bash", detected: false, enabled: true, loader_status: "installed" }],
  });
  assert.deepEqual(undetected.invalidEnabled, ["bash"]);
});

test("shell option states distinguish enabled, invalid, disabled, missing and WSL", () => {
  assert.equal(shellOptionState(status({ enabled: true, loader_status: "installed" })), "enabled");
  assert.equal(shellOptionState(status({ enabled: true, loader_status: "missing" })), "loader-invalid");
  assert.equal(shellOptionState(status({ enabled: false })), "disabled");
  assert.equal(shellOptionState(status({ detected: false })), "not-installed");
  assert.equal(shellOptionState(status({ wsl: true })), "wsl");

  assert.equal(shellOptionStateLabel("enabled", "en"), "enabled");
  assert.equal(shellOptionStateLabel("not-installed", "zh"), "未安装");
  assert.equal(shellLoaderLabel("installed", "en"), "loader installed");
  assert.equal(shellLoaderLabel("unavailable", "zh"), "未设置配置文件");
  assert.equal(shellLoaderLabel("mystery", "en"), "mystery");
  assert.equal(shellSourceLabel("known_path", "en"), "known install path");
  assert.equal(shellSourceLabel("manual", "zh"), "手动路径");
  assert.equal(shellSourceLabel("mystery", "zh"), "mystery");
});

test("default wizard selection never enables a merely detected shell", () => {
  const rows = [
    status({ shell: "bash", enabled: true }),
    status({ shell: "zsh", loader_status: "installed" }),
    status({ shell: "powershell5", detected: true }),
    status({ shell: "powershell7", wsl: true, loader_status: "installed" }),
  ];
  assert.deepEqual(defaultWizardSelection(rows), ["bash", "zsh"]);
  assert.deepEqual(defaultWizardSelection([]), []);
});

test("wizard readiness blocks WSL and shells that still need a path", () => {
  const rows = [
    status({ shell: "bash", action: "install_loader" }),
    status({ shell: "zsh", detected: false, executable: null, loader_target: null, action: "needs_path" }),
    status({ shell: "powershell7", wsl: true, action: "wsl_manual" }),
  ];
  assert.deepEqual(wizardReadiness(rows, [], {}), {
    ready: false,
    blocked: [],
    needsPath: [],
  });
  const missingPath = wizardReadiness(rows, ["bash", "zsh"], {});
  assert.equal(missingPath.ready, false);
  assert.deepEqual(missingPath.needsPath, ["zsh"]);
  assert.deepEqual(
    wizardReadiness(rows, ["bash", "zsh"], { zsh: { executable: "/opt/zsh" } }).needsPath,
    ["zsh"],
    "a profile target is still required",
  );
  assert.equal(
    wizardReadiness(rows, ["bash", "zsh"], { zsh: { executable: "/opt/zsh", profile: " ~/.zshrc " } }).ready,
    true,
  );
  const wsl = wizardReadiness(rows, ["bash", "powershell7"], {});
  assert.equal(wsl.ready, false);
  assert.deepEqual(wsl.blocked, ["powershell7"]);
  assert.equal(
    wizardReadiness(rows, ["bash", "powershell7"], { powershell7: { executable: "C:\\Program Files\\PowerShell\\7\\pwsh.exe" } }).ready,
    true,
    "a manual native executable unblocks a WSL row",
  );
});

test("shell setup argument envelopes trim optional paths and omit blanks", () => {
  assert.deepEqual(shellSetupArgs("bash"), { shell: "bash" });
  assert.deepEqual(shellSetupArgs("bash", { executable: "  ", profile: " \t" }), { shell: "bash" });
  assert.deepEqual(
    shellSetupArgs("zsh", { executable: " C:\\Program Files\\Git\\bin\\bash.exe ", profile: " ~/.zshrc " }),
    { shell: "zsh", executable: "C:\\Program Files\\Git\\bin\\bash.exe", profile: "~/.zshrc" },
  );
  assert.deepEqual(shellEnableArgs([" bash ", "bash", "", "zsh"]), { shells: ["bash", "zsh"] });
  assert.deepEqual(shellSetShellEnabledArgs("bash", false), { shell: "bash", enabled: false });
  assert.deepEqual(shellDismissDetectedArgs([" zsh ", "zsh", ""]), { shells: ["zsh"] });
  assert.equal(CLEAR_OVERRIDE, "__aliasmgr_default__");
  assert.deepEqual(
    shellSetupArgs("bash", { executable: CLEAR_OVERRIDE, profile: CLEAR_OVERRIDE }),
    { shell: "bash", executable: CLEAR_OVERRIDE, profile: CLEAR_OVERRIDE },
    "clear sentinels must reach the backend",
  );
  assert.deepEqual(
    shellSetupArgs("bash", { clearExecutable: true, clearProfile: true }),
    { shell: "bash", executable: CLEAR_OVERRIDE, profile: CLEAR_OVERRIDE },
    "clear flags map to the backend sentinel without showing it in the field",
  );
  assert.deepEqual(
    shellSetupArgs("bash", { executable: " /bin/bash ", clearExecutable: false, profile: "" }),
    { shell: "bash", executable: "/bin/bash" },
  );
});

test("setup errors map stable prefixes to localized copy in both languages", () => {
  assert.match(setupErrorMessage("setup_not_ready: bash executable was not found", "en"), /not available/);
  assert.match(setupErrorMessage("setup_config: must be absolute", "en"), /absolute paths/);
  assert.match(setupErrorMessage("setup_not_ready: WSL", "zh"), /找不到/);
  assert.match(setupErrorMessage("setup_unsupported", "zh"), /无法集成/);
  assert.match(setupErrorMessage("setup_permission", "en"), /Permission denied/);
  assert.match(setupErrorMessage("setup_missing", "en"), /does not exist/);
  assert.match(setupErrorMessage("setup_io", "en"), /I\/O error/);
  assert.equal(setupErrorMessage("something else", "en"), "something else");
});

test("setup plans and outcomes normalize per-step results", () => {
  const plan = normalizeShellSetupPlan({
    shell: "bash",
    detected: true,
    executable: "/bin/bash",
    source: "known_path",
    version: null,
    wsl: false,
    enabled: false,
    action: "install_loader",
    loader_status: "missing",
    loader_target: "/home/me/.bashrc",
    loader_error: null,
    preview_target: "/home/me/.bashrc",
    loader_block: "# >>> aliasmgr >>>",
    default_profile: "/home/me/.bashrc",
  });
  assert.equal(plan.loaderStatus, "missing");
  assert.equal(plan.previewTarget, "/home/me/.bashrc");
  assert.equal(normalizeShellSetupPlan(null).action, "needs_path");

  const outcome = normalizeShellSetupOutcome({
    shell: "bash",
    enabled: true,
    executable: "/bin/bash",
    loader_target: "/home/me/.bashrc",
    loader_changed: true,
    loader_installed: true,
    loader_error: null,
    loader_error_code: null,
    sync: { revision: 4, failed: false, results: [{ shell: "bash", status: "ok" }] },
    sync_error: null,
    warnings: [],
    reload_command: "source '/root/generated/bash.sh'",
  });
  assert.equal(outcome.loaderChanged, true);
  assert.equal(outcome.reloadCommand, "source '/root/generated/bash.sh'");
  assert.equal(setupOutcomeFailed(outcome), false);
  assert.ok(shellSetupOutcomeLines(outcome, "en").some((line) => /Loader installed/.test(line)));
  assert.ok(shellSetupOutcomeLines(outcome, "en").some((line) => /Reload this terminal/.test(line)));

  const failed = normalizeShellSetupOutcome({
    shell: "bash",
    loader_error: "malformed markers",
    loader_error_code: "loader_unsafe",
    sync_error: null,
  });
  assert.equal(setupOutcomeFailed(failed), true);
  assert.ok(shellSetupOutcomeLines(failed, "zh").some((line) => /加载器/.test(line)));

  const syncFailed = normalizeShellSetupOutcome({
    shell: "zsh",
    enabled: true,
    loader_installed: true,
    sync: {
      revision: 4,
      failed: true,
      results: [{ shell: "zsh", status: "failed", error_code: "sync_permission" }],
    },
  });
  assert.equal(setupOutcomeFailed(syncFailed), true);
  assert.ok(shellSetupOutcomeLines(syncFailed, "en").some((line) => /Sync failed/.test(line)));
});

test("loader action plans normalize impact fields and reject unknown values defensively", () => {
  const plan = normalizeLoaderActionPlan({
    shell: '"bash"',
    action: "uninstall",
    target: "/home/me/.bashrc",
    current: "other_config_root",
    shared_with: ["zsh", "", "powershell7"],
    enabled: true,
    detected: true,
    wsl: false,
    block: null,
    current_block: "# >>> Alias Manager >>>",
    block_change: "remove",
    enabled_change: false,
    backup_dir: "/home/me/backups/rc",
    backup_keep: 3.9,
    backup_will_create: true,
    blocked: null,
  });
  assert.equal(plan.shell, "bash");
  assert.equal(plan.action, "uninstall");
  assert.equal(plan.target, "/home/me/.bashrc");
  assert.equal(plan.current, "other_config_root");
  assert.deepEqual(plan.sharedWith, ["zsh", "powershell7"]);
  assert.equal(plan.enabled, true);
  assert.equal(plan.detected, true);
  assert.equal(plan.wsl, false);
  assert.equal(plan.block, null);
  assert.equal(plan.currentBlock, "# >>> Alias Manager >>>");
  assert.equal(plan.blockChange, "remove");
  assert.equal(plan.enabledChange, false);
  assert.equal(plan.backupDir, "/home/me/backups/rc");
  assert.equal(plan.backupKeep, 3);
  assert.equal(plan.backupWillCreate, true);
  assert.equal(plan.blocked, null);

  const blocked = normalizeLoaderActionPlan({
    shell: "bash",
    action: "delete",
    current: "unsafe",
    blocked: { code: "loader_unsafe", detail: "unpaired markers" },
  });
  assert.equal(blocked.action, "install_repair", "unknown actions fall back to the non-destructive install/repair");
  assert.equal(blocked.current, "unsafe");
  assert.equal(blocked.blockChange, "none");
  assert.equal(blocked.enabledChange, null);
  assert.equal(blocked.backupKeep, 0);
  assert.deepEqual(blocked.blocked, { code: "loader_unsafe", detail: "unpaired markers" });
  assert.deepEqual(normalizeLoaderActionPlan(null), {
    shell: "",
    action: "install_repair",
    target: null,
    current: "missing",
    sharedWith: [],
    enabled: false,
    detected: false,
    wsl: false,
    block: null,
    currentBlock: null,
    blockChange: "none",
    enabledChange: null,
    backupDir: null,
    backupKeep: 0,
    backupWillCreate: false,
    blocked: null,
  });

  const outcome = normalizeLoaderActionOutcome({
    shell: "bash",
    action: "install_repair",
    target: "/home/me/.bashrc",
    loader_changed: true,
    block_change: "replace",
    loader_installed: true,
    enabled: true,
    enabled_changed: true,
    backup_created: true,
    backup_dir: "/home/me/backups/rc",
  });
  assert.equal(outcome.action, "install_repair");
  assert.equal(outcome.blockChange, "replace");
  assert.equal(outcome.loaderInstalled, true);
  assert.equal(outcome.enabledChanged, true);
  assert.equal(outcome.backupCreated, true);
  assert.equal(outcome.backupDir, "/home/me/backups/rc");
  const empty = normalizeLoaderActionOutcome(null);
  assert.equal(empty.action, "install_repair");
  assert.equal(empty.loaderChanged, false);
  assert.equal(empty.blockChange, "none");

  assert.deepEqual(shellLoaderActionArgs(" bash ", "install_repair"), { shell: "bash", action: "install_repair" });
  assert.deepEqual(shellLoaderActionArgs("bash", "uninstall"), { shell: "bash", action: "uninstall" });
  assert.deepEqual(
    shellLoaderActionArgs("bash", "bogus" as never),
    { shell: "bash", action: "install_repair" },
    "unknown actions must never reach the backend as destructive",
  );
});

test("loader action impact copy, blockers and results are localized by code", () => {
  assert.equal(loaderBlockStateLabel("missing", "en"), "missing (no managed block)");
  assert.equal(loaderBlockStateLabel("valid", "zh"), "有效（预期区块位于末尾）");
  assert.equal(loaderBlockStateLabel("stale", "en"), "stale (hand-edited or relocated block)");
  assert.equal(loaderBlockStateLabel("other_config_root", "en"), "points to another config root");
  assert.equal(loaderBlockStateLabel("other_config_root", "zh"), "指向另一个配置根");
  assert.equal(loaderBlockStateLabel("unreadable", "en"), "unreadable profile");
  assert.equal(loaderBlockStateLabel("unsafe", "en"), "unsafe markers (unpaired, duplicated or out of order)");
  assert.equal(loaderBlockStateLabel("unavailable", "zh"), "没有配置文件目标");
  assert.equal(loaderBlockStateLabel("error", "en"), "configuration or target error");
  assert.equal(loaderBlockStateLabel("mystery", "en"), "mystery");

  assert.match(loaderBlockChangeLabel("write", "en"), /Write the marked loader block/);
  assert.match(loaderBlockChangeLabel("replace", "zh"), /替换现有/);
  assert.match(loaderBlockChangeLabel("remove", "en"), /Remove the marked loader block/);
  assert.match(loaderBlockChangeLabel("none", "zh"), /不会重写配置文件/);
  assert.equal(loaderBlockChangeLabel("mystery", "en"), "mystery");

  const base = normalizeLoaderActionPlan({ shell: "bash", action: "install_repair" });
  assert.equal(loaderEnabledIntentLabel({ shell: "bash", enabledChange: true }, "en"), "Enable Bash after the loader is written");
  assert.equal(loaderEnabledIntentLabel({ shell: "bash", enabledChange: false }, "zh"), "移除加载器后禁用 Bash");
  assert.equal(loaderEnabledIntentLabel({ shell: "bash", enabledChange: null }, "en"), "No change");
  assert.equal(loaderSharedCaveat(base, "en"), null);
  const shared = normalizeLoaderActionPlan({ shell: "bash", shared_with: ["zsh", "powershell7"] });
  assert.match(loaderSharedCaveat(shared, "en") ?? "", /Zsh, PowerShell 7/);
  assert.match(loaderSharedCaveat(shared, "zh") ?? "", /Zsh、PowerShell 7|Zsh, PowerShell 7/);

  const noBackup = normalizeLoaderActionPlan({ shell: "bash", backup_will_create: false });
  assert.match(loaderBackupNotice(noBackup, "en"), /No profile backup needed/);
  assert.match(loaderBackupNotice(noBackup, "zh"), /无需备份配置文件/);
  const backup = normalizeLoaderActionPlan({
    shell: "bash",
    backup_will_create: true,
    backup_dir: "/last/backups/rc",
    backup_keep: 5,
  });
  assert.equal(loaderBackupNotice(backup, "en"), "The existing profile is backed up to /last/backups/rc before writing (retain 5).");
  assert.match(loaderBackupNotice(backup, "zh"), /\/last\/backups\/rc/);

  assert.equal(loaderBlockedText(base, "en"), null);
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "wsl_manual", detail: "wsl" } }), "en") ?? "",
    /WSL bash is integrated inside the Linux distribution/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "wsl_manual", detail: "wsl" } }), "zh") ?? "",
    /WSL/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "loader_unavailable", detail: "" } }), "en") ?? "",
    /No profile\/RC target resolves/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "loader_unsafe", detail: "" } }), "en") ?? "",
    /unpaired, duplicated or out-of-order/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "loader_unreadable", detail: "invalid utf-8" } }), "en") ?? "",
    /cannot be read \(invalid utf-8\)/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "loader_config", detail: "must be absolute" } }), "en") ?? "",
    /configuration is invalid \(must be absolute\)/,
  );
  assert.match(
    loaderBlockedText(normalizeLoaderActionPlan({ blocked: { code: "loader_permission", detail: "denied" } }), "en") ?? "",
    /cannot be read \(denied\)/,
  );

  const wrote = normalizeLoaderActionOutcome({
    shell: "bash",
    action: "install_repair",
    target: "/home/me/.bashrc",
    loader_changed: true,
    block_change: "write",
    loader_installed: true,
    enabled: true,
    enabled_changed: true,
    backup_created: true,
    backup_dir: "/home/me/backups/rc",
  });
  const writtenLines = loaderActionOutcomeLines(wrote, "en");
  assert.ok(writtenLines.some((line) => line.includes("Loader written at /home/me/.bashrc.")));
  assert.ok(writtenLines.some((line) => line.includes("Bash enabled.")));
  assert.ok(writtenLines.some((line) => line.includes("Profile backup kept in /home/me/backups/rc.")));
  const replaced = normalizeLoaderActionOutcome({
    shell: "bash",
    action: "install_repair",
    target: "/home/me/.bashrc",
    loader_changed: true,
    block_change: "replace",
    loader_installed: true,
    enabled: false,
    enabled_changed: false,
  });
  const replacedLines = loaderActionOutcomeLines(replaced, "zh");
  assert.ok(replacedLines.some((line) => line.includes("替换或移动")));
  assert.ok(replacedLines.some((line) => line.includes("启用意图未变化")));
  const removed = normalizeLoaderActionOutcome({
    shell: "zsh",
    action: "uninstall",
    target: "/home/me/.zshrc",
    loader_changed: true,
    block_change: "remove",
    loader_installed: false,
    enabled: false,
    enabled_changed: true,
  });
  const removedLines = loaderActionOutcomeLines(removed, "en");
  assert.ok(removedLines.some((line) => line.includes("Loader removed from /home/me/.zshrc.")));
  assert.ok(removedLines.some((line) => line.includes("Zsh disabled.")));
  const unchanged = loaderActionOutcomeLines(normalizeLoaderActionOutcome({
    shell: "zsh",
    action: "install_repair",
    target: "/home/me/.zshrc",
    block_change: "none",
  }), "en");
  assert.ok(unchanged.some((line) => line.includes("already up to date")));

  assert.match(loaderActionErrorMessage("loader_not_ready", "en"), /not available for this shell/);
  assert.match(loaderActionErrorMessage("loader_unavailable", "zh"), /没有配置文件\/RC 目标/);
  assert.match(loaderActionErrorMessage("loader_permission", "en"), /access was denied/);
  assert.equal(loaderActionErrorMessage("raw failure text", "en"), "raw failure text");
});

test("preflight normalization and messages stay localized and code-driven", () => {
  const preflight = normalizeAliasPreflight({
    ok: false,
    problems: [
      { shell: "bash", code: "shell_disabled", message: "bash integration is not enabled" },
      { shell: "powershell7", code: "loader_missing", message: "missing" },
      { shell: "zsh", code: "loader_unsafe", message: "unsafe", loader_target: "/home/me/.zshrc" },
    ],
  });
  assert.equal(preflight.ok, false);
  assert.equal(preflight.problems.length, 3);
  assert.match(preflightProblemText(preflight.problems[0], "en"), /Bash is not enabled/);
  assert.match(preflightProblemText(preflight.problems[1], "zh"), /PowerShell 7 尚未安装加载器/);
  assert.match(preflightProblemText(preflight.problems[2], "en"), /integration is invalid/);
  assert.match(preflightMessage(preflight, "en"), /would not load/);
  assert.equal(normalizeAliasPreflight({ ok: true }).ok, true);
  assert.equal(normalizeAliasPreflight({ ok: false, problems: [] }).ok, false);
});

test("auto-sync notices surface success, partial failure and orchestration errors", () => {
  const skipped = autoSyncNotice(normalizeAutoSync({ attempted: false, skipped_reason: "disabled" }), "en");
  assert.equal(skipped.tone, "none");
  assert.equal(skipped.text, "");

  const ok = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 7,
      failed: false,
      results: [
        { shell: "bash", status: "ok", reload_command: "source /root/generated/bash.sh", loader_installed: true },
        { shell: "powershell7", status: "ok", reload_command: ". 'C:\\root\\generated\\powershell7.ps1'", loader_installed: true },
      ],
    },
  }), "en");
  assert.equal(ok.tone, "ok");
  assert.match(ok.text, /2 shell/);
  assert.match(ok.text, /revision 7/);
  assert.equal(ok.reloadCommands.length, 2);

  const partial = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 8,
      failed: true,
      results: [
        { shell: "bash", status: "ok", reload_command: "source /bash.sh", loader_installed: true },
        { shell: "zsh", status: "failed", error_code: "sync_permission", reload_command: "source /zsh.sh", loader_installed: true },
      ],
    },
  }), "en");
  assert.equal(partial.tone, "warning");
  assert.match(partial.text, /Zsh/);
  assert.match(partial.text, /permission/i);
  assert.doesNotMatch(partial.text, /^Saved and synced/);
  assert.equal(partial.reloadCommands.length, 1, "only the successful, loader-installed shell gets a reload command");
  assert.match(partial.reloadCommands[0], /Bash/);

  const error = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    error: "database is locked",
    error_code: "sync_locked",
  }), "zh");
  assert.equal(error.tone, "warning");
  assert.match(error.text, /数据库/);
  assert.match(error.text, /database is locked/);

  // A successful sync without a loader is not a success notice: new
  // terminals would not load the generated file.
  const noLoader = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 11,
      failed: false,
      results: [
        { shell: "bash", status: "ok", loader_installed: false, loader_error_code: "loader_missing" },
      ],
    },
  }), "en");
  assert.equal(noLoader.tone, "warning");
  assert.match(noLoader.text, /will not load/);
  assert.match(noLoader.text, /profile path could not be found/);
  assert.deepEqual(noLoader.reloadCommands, [], "a shell without a loader gets no reload command");

  // A shell with no loadable profile (e.g. PowerShell 5.1 on Linux) must not
  // produce a dot-source command that could never work.
  const unsupported = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 12,
      failed: false,
      results: [
        { shell: "powershell5", status: "ok", reload_command: ". '/tmp/generated/powershell5.ps1'", loader_installed: false, loader_error_code: "loader_unsupported" },
      ],
    },
  }), "en");
  assert.deepEqual(unsupported.reloadCommands, []);

  // Partial failures append the loader warning instead of hiding it.
  const partialWithLoader = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 9,
      failed: true,
      results: [
        { shell: "bash", status: "ok", reload_command: "source /bash.sh", loader_installed: false, loader_error_code: "loader_missing" },
        { shell: "zsh", status: "failed", error_code: "sync_permission", reload_command: "source /zsh.sh" },
      ],
    },
  }), "en");
  assert.equal(partialWithLoader.tone, "warning");
  assert.match(partialWithLoader.text, /will not load/);
  assert.match(partialWithLoader.text, /profile path could not be found/);
  assert.doesNotMatch(partial.text, /will not load/, "a loader-installed success produces no loader warning");
});

test("save and delete results keep the draft when preflight blocks", () => {
  const blocked = normalizeSaveAliasResult({
    saved: false,
    alias: null,
    preflight: { ok: false, problems: [{ shell: "bash", code: "shell_disabled", message: "no" }] },
    auto_sync: { attempted: false, skipped_reason: "preflight" },
  });
  assert.equal(blocked.saved, false);
  assert.equal(blocked.alias, null);
  assert.equal(blocked.preflight.ok, false);
  assert.equal(blocked.autoSync.skippedReason, "preflight");

  const saved = normalizeSaveAliasResult({
    saved: true,
    alias: { name: "gs" },
    preflight: { ok: true, problems: [] },
    auto_sync: { attempted: true, run: { revision: 1, failed: false, results: [] } },
  });
  assert.equal(saved.saved, true);
  assert.equal(saved.alias?.name, "gs");
  assert.equal(saved.autoSync.attempted, true);

  const deleted = normalizeDeleteAliasResult({ deleted: true, auto_sync: { attempted: true } });
  assert.equal(deleted.deleted, true);
  assert.equal(deleted.autoSync.attempted, true);
  assert.equal(normalizeDeleteAliasResult(null).deleted, false);
});

test("sync run counts and failure flags stay consistent with normalized rows", () => {
  const run = syncRun([
    { shell: "bash", status: "ok", reload_command: "source /bash.sh" },
    { shell: "zsh", status: "failed", error_code: "sync_failed" },
  ], 9);
  assert.equal(run.failed, true);
  assert.equal(run.results.length, 2);
  assert.equal(run.revision, 9);
  assert.equal(run.results.filter((result) => result.status === "failed").length, 1);
});

test("every shell setup translation exists in both dictionaries and is translated", () => {
  assert.deepEqual(translationIssues(), []);
  const keys = translationKeys().filter((key) => (
    key.startsWith("shellSetup.")
    || key.startsWith("preflight.")
    || key.startsWith("autoSync.")
    || key === "settings.autoSync"
    || key === "common.close"
  ));
  assert.ok(keys.length >= 80, `expected the full shell setup copy, got ${keys.length}`);
  for (const key of keys) {
    assert.ok(t("en", key).trim().length > 0, `en:${key} is empty`);
    assert.ok(t("zh", key).trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(t("en", key), t("zh", key), `${key} is not translated`);
  }
  assert.match(t("zh", "autoSync.partial"), /同步失败/);
  assert.match(t("en", "preflight.shellDisabled", { shell: "Bash" }), /Bash is not enabled/);
});

// ── component and command source contracts ────────────────────────

async function component(name: string): Promise<string> {
  return readFile(new URL(`./components/${name}.tsx`, import.meta.url), "utf8");
}

test("first-run wizard exposes selection, preview, apply and skip", async () => {
  const wizard = await component("ShellSetupWizard");
  for (const fragment of [
    "defaultWizardSelection",
    "wizardReadiness",
    "shell_setup_plan",
    "shell_setup_apply",
    "shell_setup_skip",
    "shellSetup.preview",
    "shellSetup.apply",
    "shellSetup.skip",
    "shellSetup.wslHint",
    "shellSetup.notDetectedHint",
    "normalizeShellSetupPlan",
    "normalizeShellSetupOutcome",
    "shellSetupArgs",
    'role="alert"',
  ]) {
    assert.ok(wizard.includes(fragment), `wizard is missing ${fragment}`);
  }
  assert.equal(/eval\(|new Function|child_process/.test(wizard), false);
});

test("startup banner keeps setup outcomes visible and uses per-shell toggles", async () => {
  const banner = await component("ShellStartupBanner");
  for (const fragment of [
    "shell_setup_apply",
    "shell-invalid-banner",
    "shell_dismiss_detected",
    "normalizeShellSetupOutcome",
    "shellSetupOutcomeLines",
    "setupOutcomeFailed",
    "acknowledge",
    "firstError",
    "recordOutcomes(next)",
    "loaderError",
    "syncError",
    "shellSetup.reenable",
    "shellSetup.ignore",
    "shellSetup.invalidBodyMany",
    "shellSetup.notConfiguredTitle",
    "shellSetup.newDetectedTitle",
    "shellSetup.openSetup",
    "onIgnore",
    "onOpenSetup",
  ]) {
    assert.ok(banner.includes(fragment), `banner is missing ${fragment}`);
  }
  assert.equal(/eval\(|new Function|child_process/.test(banner), false);
});

test("settings shell panel reuses status, per-shell toggles and clear-override sentinels", async () => {
  const panel = await component("ShellSettingsPanel");
  for (const fragment of [
    "shell_status",
    "shell_set_shell_enabled",
    "shell_setup_plan",
    "shell_setup_apply",
    "shell_loader_plan",
    "shell_loader_apply",
    "ShellLoaderDialog",
    "normalizeLoaderActionPlan",
    "normalizeLoaderActionOutcome",
    "shellLoaderActionArgs",
    "loaderActionOutcomeLines",
    "loaderActionErrorMessage",
    "openLoaderPlan",
    "confirmLoaderAction",
    "cancelLoaderAction",
    "shellSetup.installLoader",
    "shellSetup.repairLoader",
    "shellSetup.removeLoader",
    "shellSetup.wslHint",
    "status.wsl",
    "status.loader_target",
    "initialStatuses",
    "active",
    "clearOverride",
    "clearExecutable",
    "clearProfile",
    "shellSetup.clearExecutable",
    "shellSetup.clearProfile",
    "shellSetup.overrideCleared",
    "initialStatuses,",
    "lastAdoptedStatuses",
    "initialStatuses === lastAdoptedStatuses.current",
    "editing !== null || busy !== null",
    "shellSetup.rescan",
    "shellSetup.executable",
    "shellSetup.profile",
    "shellSetup.loaderTarget",
    "shellSetup.toggleAria",
    "shellSetup.moreActionsAria",
    "shellSetup.update",
    "focusToken",
    "normalizeShellStatuses",
  ]) {
    assert.ok(panel.includes(fragment), `settings panel is missing ${fragment}`);
  }
  assert.equal(panel.includes("{t(\"shellSetup.enable\")}"), false, "enable/disable moved into the switch");
  assert.equal(panel.includes("{t(\"shellSetup.disable\")}"), false);
  assert.equal(panel.includes("appStatusesUsed"), false, "status adoption must not be one-shot");
  assert.equal(panel.includes("[field]: CLEAR_OVERRIDE"), false, "the sentinel must not drive the visible field");
  assert.match(panel, /value=\{override\.executable \?\? ""\}/);
  assert.equal(/eval\(|new Function|child_process/.test(panel), false);

  // Stale loader outcomes are cleared by every competing refresh/action.
  const outcomeClears = (panel.match(/setLoaderOutcome\(null\)/g) ?? []).length;
  assert.ok(outcomeClears >= 6, `expected loader outcome resets on load/replaceStatuses/preview/apply/open/confirm, got ${outcomeClears}`);
  const loadStart = panel.indexOf("const load = useCallback");
  const loadBody = panel.slice(loadStart, panel.indexOf("// Adopt only", loadStart));
  assert.match(loadBody, /setLoaderOutcome\(null\)/, "load/rescan must clear a stale loader outcome");
  for (const [name, next] of [
    ["replaceStatuses", "const disable ="],
    ["preview", "const startEditing ="],
    ["apply", "const openLoaderPlan ="],
    ["openLoaderPlan", "const confirmLoaderAction ="],
  ] as const) {
    const start = panel.indexOf(`const ${name} =`);
    assert.ok(start >= 0, `missing ${name}`);
    const body = panel.slice(start, panel.indexOf(next, start));
    assert.match(body, /setLoaderOutcome\(null\)/, `${name} must clear a stale loader outcome`);
  }
  // Confirm refreshes status before showing the fresh result, and an apply
  // error keeps the dialog error while refreshing shell_status for partial
  // loader changes.
  const confirmStart = panel.indexOf("const confirmLoaderAction =");
  const confirm = panel.slice(confirmStart, panel.indexOf("const cancelLoaderAction", confirmStart));
  assert.match(confirm, /setLoaderOutcome\(null\)/);
  assert.ok(
    confirm.indexOf("await load()") < confirm.indexOf("setLoaderOutcome(result)"),
    "fresh loader outcome must be set after the status refresh",
  );
  assert.ok(
    confirm.indexOf("await load()") < confirm.indexOf("setLoaderPlan(null)"),
    "the dialog closes after the status refresh so focus can return to a re-enabled trigger",
  );
  const catchStart = confirm.indexOf("} catch (reason)");
  assert.ok(catchStart >= 0, "confirmLoaderAction must catch apply errors");
  const catchBody = confirm.slice(catchStart);
  assert.ok(
    catchBody.indexOf("setLoaderError(") < catchBody.indexOf("await load()"),
    "apply error keeps the dialog error and then refreshes statuses",
  );
  assert.match(catchBody, /await load\(\)/, "apply error path must refresh shell status");
});

test("loader impact dialog requires explicit confirmation and shows blockers, backup and data boundary", async () => {
  const dialog = await component("ShellLoaderDialog");
  for (const fragment of [
    'labelledBy="shell-loader-dialog-title"',
    "busy={busy}",
    "initialFocusRef={cancelRef}",
    "onRequestClose={onCancel}",
    "opener={opener}",
    'testId="shell-loader-dialog"',
    "loaderActionLabel",
    "loaderBlockStateLabel",
    "loaderBlockChangeLabel",
    "loaderEnabledIntentLabel",
    "loaderBackupNotice",
    "loaderSharedCaveat",
    "loaderBlockedText",
    "shellSetup.loaderAction.intro",
    "shellSetup.loaderAction.target",
    "shellSetup.loaderAction.current",
    "shellSetup.loaderAction.blockChange",
    "shellSetup.loaderAction.enabledIntent",
    "shellSetup.loaderAction.backup",
    "shellSetup.loaderAction.currentBlock",
    "shellSetup.loaderAction.block",
    "shellSetup.loaderAction.dataUntouched",
    "shellSetup.loaderAction.dialogKeys",
    "shellSetup.loaderAction.confirm",
    "common.cancel",
    "onConfirm",
    "onCancel",
    "disabled={busy || Boolean(plan.blocked)}",
    "role=\"alert\"",
    "shell-loader-shared",
  ]) {
    assert.ok(dialog.includes(fragment), `loader dialog is missing ${fragment}`);
  }
  assert.equal(/eval\(|new Function|child_process|dangerouslySetInnerHTML/.test(dialog), false);
  assert.equal(dialog.includes("original_definition"), false);
  const modal = await component("Modal");
  for (const fragment of [
    'role={role}', 'aria-modal="true"', "aria-labelledby={labelledBy}", "aria-describedby={describedBy}",
    "if (busyRef.current) return;", "isolateBackground", "resolveFocusTrapIndex", 'event.key === "Escape"',
  ]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
});

test("wizard labels shell options and blocks saves through the shared preflight", async () => {
  const wizard = await component("AliasWizard");
  for (const fragment of [
    "shell_status",
    "shellStatuses",
    "normalizeShellStatuses",
    "shellOptionStateLabel",
    "shellOptionState",
    "shellLoaderLabel",
    "preflightMessage",
    "preflight.openSetup",
    "onOpenShellSetup",
    "preflight.draftKept",
  ]) {
    assert.ok(wizard.includes(fragment), `alias wizard is missing ${fragment}`);
  }
  assert.match(wizard, /onSave\(finalized\)/);
});

test("App wires startup state, the first-run wizard, banner and auto-sync notices", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "shell_startup_state",
    "normalizeShellStartupState",
    "ShellSetupWizard",
    "ShellStartupBanner",
    "autoSyncNotice",
    "normalizeSaveAliasResult",
    "normalizeDeleteAliasResult",
    "onOpenShellSetup",
    "focusShellsToken",
    "shellStatuses",
    "active={page === \"settings\"}",
    "ignoreShellWarning",
    "shell-startup-error",
    "shellSetup.startupErrorTitle",
    'data-testid="auto-sync-notice"',
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
});

test("Tauri registers the shell setup, startup and preflight commands", async () => {
  const main = await readFile(new URL("../../src-tauri/src/main.rs", import.meta.url), "utf8");
  for (const command of [
    "shell_status",
    "shell_startup_state",
    "shell_set_enabled",
    "shell_set_shell_enabled",
    "shell_dismiss_detected",
    "shell_setup_plan",
    "shell_setup_apply",
    "shell_setup_skip",
    "preflight_alias_shells",
    "shell_loader_plan",
    "shell_loader_apply",
  ]) {
    assert.match(main, new RegExp(`commands::${command}`), `${command} is not registered`);
  }
});

test("heavy Tauri commands run off the UI thread with command(async)", async () => {
  // Normalize CRLF so the assertion works on Windows checkouts with
  // core.autocrlf=true as well as LF checkouts.
  const commands = (await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8"))
    .replace(/\r\n/g, "\n");
  for (const command of [
    "startup_status",
    "create_alias",
    "update_alias",
    "delete_alias",
    "doctor_status",
    "sync_aliases",
    "shell_status",
    "shell_startup_state",
    "shell_set_enabled",
    "shell_set_shell_enabled",
    "shell_dismiss_detected",
    "shell_setup_plan",
    "shell_setup_apply",
    "shell_install",
    "shell_loader_plan",
    "shell_loader_apply",
    "import_confirm_content",
    "scan_overrides",
  ]) {
    assert.match(
      commands,
      new RegExp(`#\\[tauri::command\\(async\\)\\]\\r?\\npub fn ${command}\\b`),
      `${command} must use #[tauri::command(async)]`,
    );
  }
});

test("shell setup surfaces never read raw profile text or execute commands", async () => {
  const sources = [
    await component("ShellSetupWizard"),
    await component("ShellStartupBanner"),
    await component("ShellSettingsPanel"),
    await component("ShellLoaderDialog"),
    await component("AliasWizard"),
    await readFile(new URL("./App.tsx", import.meta.url), "utf8"),
    await readFile(new URL("./components/ImportPanel.tsx", import.meta.url), "utf8"),
  ].join("\n");
  for (const forbidden of [
    "original_definition",
    "recovery_text",
    "dangerouslySetInnerHTML",
    "child_process",
    "eval(",
    "new Function",
    "Invoke-Expression",
    "password",
    "api_key",
  ]) {
    assert.equal(sources.includes(forbidden), false, `unexpected ${forbidden} in shell setup surfaces`);
  }
});

test("B2: loader dialog uses the shared modal for focus, Tab trap, Escape and background inertness", async () => {
  const dialog = await component("ShellLoaderDialog");
  for (const fragment of [
    'from "./Modal"', "<Modal", 'labelledBy="shell-loader-dialog-title"', "busy={busy}",
    "initialFocusRef={cancelRef}", "onRequestClose={onCancel}", "opener={opener}",
    'testId="shell-loader-dialog"', "const cancelRef = useRef<HTMLButtonElement | null>(null);",
    "ref={cancelRef}", "onClick={onConfirm}", "opener?: HTMLElement | null",
    'role="alert"', 'data-testid="shell-loader-blocked"', 'data-testid="shell-loader-shared"',
  ]) {
    assert.ok(dialog.includes(fragment), `ShellLoaderDialog is missing ${fragment}`);
  }
  const modal = await component("Modal");
  for (const fragment of [
    "document.activeElement",
    "const focusable = visibleFocusable(dialog);",
    "resolveFocusTrapIndex",
    "opener?.isConnected && opener !== document.body && !opener.hasAttribute(\"disabled\")",
    "opener.focus()",
    'if (event.key === "Escape") {',
    "if (busyRef.current) return;",
    "onRequestCloseRef.current?.();",
    'document.addEventListener("keydown", onKeyDown)',
    'document.removeEventListener("keydown", onKeyDown)',
    'setAttribute("inert", "")',
    'setAttribute("aria-hidden", "true")',
    "restoreBackground();",
    "if (busy) dialogRef.current?.focus();",
    "aria-busy={busy || undefined}",
    "tabIndex={-1}",
    "role={role}",
    'aria-modal="true"',
    "aria-labelledby={labelledBy}",
    "aria-describedby={describedBy}",
    "onMouseDown={onBackdropMouseDown}",
  ]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
  // Escape is ignored while busy and background isolation is cleaned up.
  const escapeIndex = modal.indexOf('if (event.key === "Escape") {');
  const busyGuard = modal.indexOf("if (busyRef.current) return;", escapeIndex);
  const cancelCall = modal.indexOf("onRequestCloseRef.current?.();", escapeIndex);
  assert.ok(busyGuard > escapeIndex && cancelCall > busyGuard, "Escape must be gated by busy before cancelling");
  assert.ok(modal.indexOf("removeEventListener") < modal.indexOf("restoreBackground();"),
    "keydown listener and background inertness must both be restored on cleanup");
  assert.ok(modal.indexOf("restoreBackground();") < modal.indexOf("opener.focus()"),
    "background must be restored before focus returns to the trigger");
  const panel = await component("ShellSettingsPanel");
  for (const fragment of [
    "loaderOpenerRef",
    "loaderOpenerRef.current = resolveBusyTrigger(trigger);",
    "opener={loaderOpenerRef.current}",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  assert.equal(panel.includes("loaderOpenerRef.current = document.activeElement"), false,
    "the loader opener must be the clicked button, not the ambient focused element");
});
test("C7: shell loader actions keep their disabled reason visible and described", async () => {
  const panel = await component("ShellSettingsPanel");
  for (const fragment of [
    "const loaderReasonId = `shell-loader-reason-${status.shell}`;",
    "const loaderReason = status.wsl",
    '? t("shellSetup.wslHint")',
    '? t("shellSetup.noLoaderTarget")',
    "id={loaderReasonId}",
    "data-testid={`shell-loader-reason-${status.shell}`}",
    "title={loaderReason ?? undefined}",
    "aria-describedby={loaderReason ? loaderReasonId : undefined}",
    "{!status.loader_target && (",
    "{status.wsl && (",
  ]) {
    assert.ok(panel.includes(fragment), `shell settings panel is missing ${fragment}`);
  }
  const described = panel.match(/aria-describedby=\{loaderReason \? loaderReasonId : undefined\}/g) || [];
  assert.equal(described.length, 1, "the enable switch references the visible reason");
  assert.ok(panel.includes("describedBy={loaderReason ? loaderReasonId : undefined}"),
    "the actions menu carries the same visible reason");
  assert.ok(panel.indexOf("id={loaderReasonId}") > panel.indexOf("data-shell={status.shell}"),
    "the visible reason lives inside the shell row that references it");
  assert.equal(panel.includes('{status.wsl && <p className="hint warning">'), false,
    "the WSL reason is folded into the single described reason line");
});

// ── tier B: async busy focus recovery (B1) ────────────────────────

test("B1: shell setup wizard and startup banner restore lost busy focus", async () => {
  const wizard = await component("ShellSetupWizard");
  for (const fragment of [
    "const busyFocusRef = useRef<BusyFocusRequest | null>(null);",
    "const rescanFocusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(busy !== null, busyFocusRef);",
    "useBusyFocus(loading, rescanFocusRef);",
    "busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };",
    "rescanFocusRef.current = {",
    "target: resolveBusyTrigger(event.currentTarget),",
    "disabled={busy !== null}",
    "disabled={busy !== null || !readiness.ready}",
    "disabled={busy !== null || !readiness.ready || plans.length !== selected.length}",
    "disabled={loading || busy !== null}",
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }
  // The footer trigger is captured before each action starts (the requestClose
  // helper also calls skip() for X/Escape/overlay, so search from the footer).
  for (const call of ['void skip();', 'void preview();', 'void apply();']) {
    const callIndex = wizard.lastIndexOf(call);
    assert.ok(callIndex > 0, `missing ${call}`);
    assert.ok(wizard.lastIndexOf("busyFocusRef.current = {", callIndex) > wizard.lastIndexOf("onClick=", callIndex),
      `${call} must record the clicked trigger before running`);
  }
  assert.ok(wizard.includes("if (applied) {") && wizard.includes("void skip();"),
    "closing before apply persists the same skip as Skip for now");

  const banner = await component("ShellStartupBanner");
  for (const fragment of [
    "const focusRef = useRef<BusyFocusRequest | null>(null);",
    "const lastTriggerRef = useRef<HTMLElement | null>(null);",
    "useBusyFocus(busy !== null, focusRef);",
    "const run = async (key: string, action: () => Promise<boolean>, trigger?: Element | null) => {",
    "const target = resolveBusyTrigger(trigger);",
    "lastTriggerRef.current = target;",
    "focusRef.current = { target, fallback: visiblePageHeading };",
    "const acknowledge = (event: MouseEvent<HTMLButtonElement>) => {",
    "lastTriggerRef.current = resolveBusyTrigger(event.currentTarget);",
    "onClick={(event) => void reenableInvalid(event.currentTarget)}",
    "onClick={(event) => void ignoreInvalid(event.currentTarget)}",
    "onClick={(event) => void enableDetected(event.currentTarget)}",
    "onClick={(event) => void ignoreDetected(event.currentTarget)}",
    "invalid.forEach((shell) => onIgnore(shell));",
    "const visiblePageHeading = (): HTMLElement | null =>",
    ".page-area > div:not([hidden]) h1",
    "if (!trigger || trigger.isConnected) return;",
    "if (!active || active === document.body || !active.isConnected) visiblePageHeading()?.focus();",
    "disabled={busy !== null}",
    "onClick={acknowledge}",
  ]) {
    assert.ok(banner.includes(fragment), `ShellStartupBanner is missing ${fragment}`);
  }
  assert.equal(banner.includes("onFocus="), false, "click handlers, not focus events, record the banner trigger");
  assert.equal(banner.includes("onClick={() => onIgnore(shell)}"), false,
    "clicking without prior focus must still record the clicked Ignore button");
  const runBlock = banner.indexOf("const run = async");
  assert.ok(banner.indexOf("const target = resolveBusyTrigger(trigger);") > runBlock
    && banner.indexOf("const target = resolveBusyTrigger(trigger);") < banner.indexOf("setBusy(key);", runBlock),
    "banner actions remember the clicked trigger before busy");
});

test("startup banner re-reads startup state after a successful re-enable or enable-detected", async () => {
  const banner = await component("ShellStartupBanner");
  const reenableStart = banner.indexOf("const reenableInvalid = ");
  const enableDetectedStart = banner.indexOf("const enableDetected = ");
  const ignoreStart = banner.indexOf("const ignoreDetected = ");
  assert.ok(reenableStart > 0 && enableDetectedStart > reenableStart && ignoreStart > enableDetectedStart);
  const reenable = banner.slice(reenableStart, enableDetectedStart);
  assert.ok(reenable.includes("recordOutcomes(next);"), "re-enable keeps its setup results visible");
  assert.ok(
    reenable.indexOf("recordOutcomes(next);") < reenable.indexOf("return true;"),
    "re-enable refreshes startup state after recording the outcomes so the stale warning clears in-session",
  );
  const enableDetected = banner.slice(enableDetectedStart, ignoreStart);
  assert.ok(enableDetected.includes("recordOutcomes(next);"));
  assert.ok(
    enableDetected.indexOf("recordOutcomes(next);") < enableDetected.indexOf("return true;"),
    "enable-detected refreshes startup state after recording outcomes",
  );
  assert.ok(
    banner.includes("if (await action()) onChanged();"),
    "run() calls onChanged only when an action reports that startup state is stale",
  );
});

// ── tier B: contextual accessible names (B2) ──────────────────────

test("B2: startup banner and setup wizard actions name their shell context", async () => {
  const banner = await component("ShellStartupBanner");
  for (const fragment of [
    'const detectedShellText = detected.map((shell) => shellLabel(shell, language)).join(", ");',
    'busy === "reenable-invalid" ? t("shellSetup.reenabling") : t("shellSetup.reenable")',
    'aria-busy={busy === "reenable-invalid" || undefined}',
    'busy === "detected" ? "shellSetup.enableDetectedBusyAria" : "shellSetup.enableDetectedAria"',
    'busy === "detected-ignore" ? "shellSetup.ignoreDetectedBusyAria" : "shellSetup.ignoreDetectedAria"',
    'shellSetup.ignoreBusyAria" : "shellSetup.ignoreAria"',
    'busy === "invalid-disable" ? "shellSetup.disableShellBusyAria" : "shellSetup.disableShellAria"',
    'aria-label={t("common.dismiss")}',
    "{ shells: detectedShellText },",
    "{ shell: invalidShellText },",
    'busy === "invalid-disable" ? t("shellSetup.disabling") : t("shellSetup.disableShell")',
    'aria-label={t("shellSetup.closeResultAria", {',
    "shells: outcomes.map((outcome) => shellLabel(outcome.shell, language)).join(\", \"),",
    ': t("shellSetup.reenable")}',
    '{t("shellSetup.ignore")}',
    ': t("shellSetup.enableDetected")}',
    ': t("shellSetup.ignoreDetected")}',
    '{t("common.close")}',
  ]) {
    assert.ok(banner.includes(fragment), `ShellStartupBanner is missing ${fragment}`);
  }
  assert.equal(banner.includes('aria-label={t("shellSetup.reenable")}'), false,
    "aria-labels must add the shell context, not replace the visible copy");

  const wizard = await component("ShellSetupWizard");
  for (const fragment of [
    'aria-label={loading ? t("shellSetup.scanning") : t("shellSetup.rescanWizardAria")}',
    ': t("shellSetup.rescan")}',
    ': t("shellSetup.next")}',
    ': t("shellSetup.apply")}',
    ': t("shellSetup.skip")}',
    '{t("shellSetup.back")}',
    '{t("shellSetup.finish")}',
    't("shellSetup.stepChoose")',
    't("shellSetup.stepPreview")',
    't("shellSetup.stepResult")',
    "initialFocusRef={firstRun ? titleRef : undefined}",
    'labelledBy="shell-setup-title"',
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }
});


test("C-09: auto-sync notices use operation-specific wording for save/delete/toggle/import", () => {
  const okRun = normalizeAutoSync({
    attempted: true,
    run: {
      revision: 4,
      failed: false,
      results: [{ shell: "bash", status: "ok", reload_command: "source /bash.sh", loader_installed: true }],
    },
  });
  const partialRun = normalizeAutoSync({
    attempted: true,
    run: {
      revision: 4,
      failed: true,
      results: [
        { shell: "bash", status: "ok", reload_command: "source /bash.sh", loader_installed: true },
        { shell: "zsh", status: "failed", error_code: "sync_io", reload_command: "source /zsh.sh", loader_installed: true },
      ],
    },
  });
  const errorRun = normalizeAutoSync({ attempted: true, error: "database is locked", error_code: "sync_locked" });

  assert.equal(autoSyncNotice(okRun, "en").text, "Saved and synced 1 shell at revision 4.");
  assert.equal(autoSyncNotice(okRun, "en", "delete").text, "Deleted and synced 1 shell at revision 4.");
  assert.equal(autoSyncNotice(okRun, "en", "toggle").text, "Updated and synced 1 shell at revision 4.");
  assert.equal(autoSyncNotice(okRun, "en", "import").text, "Imported and synced 1 shell at revision 4.");
  assert.match(autoSyncNotice(okRun, "zh", "delete").text, /^已删除/);
  assert.match(autoSyncNotice(okRun, "zh", "toggle").text, /^已更新/);
  assert.match(autoSyncNotice(okRun, "zh", "import").text, /^已导入/);

  assert.match(autoSyncNotice(partialRun, "en", "delete").text, /^Deleted from the database, but/);
  assert.match(autoSyncNotice(partialRun, "en", "toggle").text, /^Updated in the database, but/);
  assert.match(autoSyncNotice(partialRun, "en", "import").text, /^Imported, but/);
  assert.doesNotMatch(autoSyncNotice(partialRun, "en", "delete").text, /^Saved to the database/);

  assert.match(autoSyncNotice(errorRun, "en", "delete").text, /^Deleted from the database, but sync could not run/);
  assert.match(autoSyncNotice(errorRun, "en", "import").text, /^Imported, but sync could not run/);
  assert.match(autoSyncNotice(errorRun, "zh", "delete").text, /^已从数据库删除/);
});

test("M-04: a missing-target sync failure names the alias target in the notice", () => {
  const partial = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 5,
      failed: true,
      results: [
        { shell: "bash", status: "failed", error: "target is missing: C:\\Tools\\app.exe", error_code: "sync_target_missing", reload_command: "source /bash.sh", loader_installed: false },
        { shell: "zsh", status: "failed", error: "target is missing: C:\\Tools\\app.exe", error_code: "sync_target_missing", reload_command: "source /zsh.sh", loader_installed: false },
      ],
    },
  }), "en");
  assert.equal(partial.tone, "warning");
  assert.match(partial.text, /Bash: Target is missing: C:\\Tools\\app\.exe/);
  assert.match(partial.text, /Zsh: Target is missing: C:\\Tools\\app\.exe/);
  assert.doesNotMatch(partial.text, /syntax check/i, "a missing target must not be reported as a syntax failure");
  assert.deepEqual(partial.reloadCommands, [], "failed shells never get reload commands");
  const zh = autoSyncNotice(normalizeAutoSync({
    attempted: true,
    run: {
      revision: 5,
      failed: true,
      results: [{ shell: "bash", status: "failed", error: "target is missing: C:\\Tools\\app.exe", error_code: "sync_target_missing" }],
    },
  }), "zh");
  assert.match(zh.text, /目标不存在：C:\\Tools\\app\.exe/);
});

test("M-12: setup error codes distinguish missing executable/profile and keep wording accurate", () => {
  assert.equal(setupErrorMessage("setup_executable_missing: /no/such/bash", "en"), "The executable does not exist: /no/such/bash");
  assert.equal(setupErrorMessage("setup_executable_missing: /no/such/bash", "zh"), "可执行文件不存在：/no/such/bash");
  assert.equal(setupErrorMessage("setup_profile_missing: /missing/dir/.bashrc", "en"), "The profile directory does not exist or the path is not a file: /missing/dir/.bashrc");
  assert.equal(setupErrorMessage("setup_profile_missing: /missing/dir/.bashrc", "zh"), "配置文件所在目录不存在，或该路径不是文件：/missing/dir/.bashrc");
  assert.equal(setupErrorMessage("setup_config: executable path must be absolute: rel", "en"), "The shell paths are invalid. Use absolute paths (a leading ~ is expanded).");
  assert.equal(setupErrorMessage("setup_not_ready: x", "en"), "The shell executable or profile is not available. Check both paths and try again.");
  assert.doesNotMatch(setupErrorMessage("setup_not_ready: x", "en"), /Provide both paths/);
  assert.equal(setupErrorMessage("setup_config: anything", "en"), "The shell paths are invalid. Use absolute paths (a leading ~ is expanded).");
  assert.equal(setupErrorMessage("setup_unknown: raw detail", "en"), "setup_unknown: raw detail");
  // Shell settings panel surfaces inline editor errors and disables Update setup without a target.
  return Promise.all([
    readFile(new URL("./components/ShellSettingsPanel.tsx", import.meta.url), "utf8"),
    readFile(new URL("./components/ShellSetupWizard.tsx", import.meta.url), "utf8"),
  ]).then(([panel, wizard]) => {
    for (const fragment of [
      "shell_setup_plan",
      "shell_setup_apply",
      "showEditorError",
      "shellSetup.useDefaults",
      "clearAllOverrides",
      "data-testid={`shell-editor-error-${status.shell}`}",
      "title={override.executable || status.executable || \"\"}",
      "title={override.profile || status.loader_target || plan?.defaultProfile || \"\"}",
      "disabled: status.wsl || !status.loader_target",
    ]) {
      assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
    }
    assert.ok(wizard.includes("shellCountLabel(next.length, latest.language())"));
    assert.ok(wizard.includes("shellCountLabel(results.length, latest.language())"));
  });
});
