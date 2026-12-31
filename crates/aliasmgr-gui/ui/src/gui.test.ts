import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  SHELLS,
  TARGET_TYPES,
  activeBusyTrigger,
  aliasArgvPreview,
  aliasDraftIssues,
  aliasFiltersActive,
  aliasSaveFocusTarget,
  claimAliasBusy,
  dedupeUninstallLoaderSummaries,
  defaultAliasShells,
  defaultNewAliasDraft,
  clearAliasFilters,
  configDirExampleCommand,
  configDirExplanation,
  configDirPlatformLabel,
  detectionSourceLabel,
  doctorActionFor,
  doctorActionLabel,
  doctorFindingText,
  emptyAliasDraft,
  environmentDisplayValue,
  environmentToRows,
  EMPTY_IMPORT_SELECTION,
  finalizeAliasDraft,
  findingCodeLabel,
  fixedArgsPlaceholderHint,
  focusIsLost,
  footerShellHealth,
  footerShellHealthLabel,
  foldRestrictionPath,
  formatCapturedAt,
  generatedPreviewErrorMessage,
  importContentArgs,
  importReportCounts,
  importSkipEntries,
  isAbsolutePath,
  isImeComposing,
  isTauriRuntime,
  isSensitiveEnvironmentKey,
  isImportableFilename,
  latestPreviewResponse,
  loaderErrorMessage,
  manualOnlyBoundary,
  mergeEditedAlias,
  nextDataVersion,
  nextDeleteFocusTarget,
  nextStatusAnnouncement,
  normalizeDoctorFindings,
  normalizeFixedArgs,
  normalizeImportReport,
  normalizeOverriddenDefinitions,
  normalizePickedImportFile,
  pickedImportErrorMessage,
  reduceImportSelection,
  normalizePreviewSnippets,
  normalizeRestriction,
  normalizeSettings,
  normalizeShells,
  normalizeShellStatuses,
  normalizeShellValue,
  normalizeSyncRun,
  normalizeUninstallConfirm,
  normalizeUninstallPreview,
  orderedSeverities,
  overrideMetadataText,
  overrideSummary,
  parseKeepCount,
  parseKeepCountInput,
  pathModeLabel,
  pathOriginLabel,
  previewAliasArgs,
  releaseAliasBusy,
  retainAutoSyncNoticeOnExternalRefresh,
  reloadCommandExplanation,
  reloadCommandLabel,
  reloadHover,
  resolveBusyTrigger,
  resolveFocusTrapIndex,
  restrictionModeLabel,
  rowsToEnvironment,
  settingsDirty,
  settingsPatch,
  settingsValidation,
  severityCounts,
  shellInstallArgs,
  shellLabel,
  shouldCancelDeleteConfirm,
  shouldRestoreBusyFocus,
  shouldRestoreRowFocus,
  statusShellText,
  statusSummaryText,
  revealInMainScroll,
  syncAliasesArgs,
  syncErrorMessage,
  syncFailureMessage,
  targetExecutableWarning,
  targetTypeExplanation,
  targetTypeLabel,
  toggleShell,
  toStringList,
  uninstallErrorMessage,
  uninstallIssueText,
  uninstallLoaderShellsText,
  uninstallLoaderStateLabel,
  uninstallOutcomeText,
  uninstallRetainedDataFiles,
  uninstallRiskSummary,
  aliasCountLabel,
  setAliasEnabledArgs,
  aliasSaveErrorMessage,
  isAliasConflictError,
  importUnsupportedEntries,
  normalizeImportWarningName,
  rebaseDraftAfterLanguageSave,
  openConfigDirErrorMessage,
  warningCountLabel,
  cwdPlaceholder,
  importFailureMessage,
  importReportView,
  isAbsoluteWorkingDirectory,
  normalizeShellSetupOutcome,
  preflightDisabledShells,
  preflightMessage,
  setupOutcomeHasSyncResults,
  setupOutcomeShowsReload,
  setupOutcomeLoaderErrorText,
  shellSetupOutcomeLines,
  showsSyncReloadCommand,
  syncMissingTarget,
  validateAliasDraft,
  wizardEnterSubmits,
} from "./lib.ts";
import { t as translateText } from "./i18n.ts";
const t = translateText;

function baseAlias() {
  return {
    ...emptyAliasDraft(),
    id: "11111111-1111-1111-1111-111111111111",
    name: "gs",
    description: "git status",
    executable: "git",
    target_type: "native_executable",
    fixed_args: ["status"],
    pass_args: false,
    working_directory: "C:\\work",
    environment: { GIT_PAGER: "cat" },
    shells: ["bash", "zsh"],
    tags: ["git"],
    revision: 7,
    path_mode: "relative_to_working_directory",
    path_origin: "cli_argument",
  };
}

// ── wizard/table helpers ──────────────────────────────────────────

test("shell constants expose the four GUI-supported shells", () => {
  assert.deepEqual([...SHELLS], ["bash", "zsh", "powershell5", "powershell7"]);
});

test("target type options exclude raw shell commands", () => {
  assert.equal(TARGET_TYPES.length, 8);
  assert.ok(TARGET_TYPES.some((option) => option.value === "native_executable"));
  assert.ok(TARGET_TYPES.some((option) => option.value === "change_directory"));
  assert.equal(TARGET_TYPES.some((option) => option.value === "raw_shell_command"), false);
});

test("clear filters resets query, fuzzy, and tags together", () => {
  assert.deepEqual(clearAliasFilters(), { query: "", fuzzy: false, tags: [] });
  assert.equal(aliasFiltersActive("git", false, []), true);
  assert.equal(aliasFiltersActive("", true, []), true);
  assert.equal(aliasFiltersActive("", false, ["work"]), true);
  assert.equal(aliasFiltersActive("   ", false, []), false);
});

test("data invalidation always advances the shared refresh token", () => {
  assert.equal(nextDataVersion(0), 1);
  assert.equal(nextDataVersion(1), 2);
  assert.equal(nextDataVersion(41), 42);
});

test("status shell text prefers installed_shells and falls back to the detected shell", () => {
  assert.equal(statusShellText(null), "—");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: "bash", detection_source: "shell_env", config_directory: "/tmp",
    installed_shells: ["powershell5", "powershell7", "powershell7"],
  }), "PowerShell 5.1, PowerShell 7");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: "bash", detection_source: "shell_env", config_directory: "/tmp",
    installed_shells: null,
  }, "zh"), "Bash (Shell 环境变量)");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: "bash", detection_source: "shell_env", config_directory: "/tmp",
    installed_shells: null,
  }, "en"), "Bash (shell environment)");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: null, detection_source: "installed", config_directory: "/tmp",
  }, "zh"), "未检测到");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: null, detection_source: "installed", config_directory: "/tmp",
  }, "en"), "none detected");
  assert.equal(statusShellText({
    version: "0.1.0", detected_shell: null, detection_source: "installed", config_directory: "/tmp",
  }), "none detected", "default language is English");
});

test("shell toggle adds and removes without mutating the input", () => {
  const shells = ["bash"];
  assert.deepEqual(toggleShell(shells, "zsh"), ["bash", "zsh"]);
  assert.deepEqual(toggleShell(shells, "bash"), []);
  assert.deepEqual(shells, ["bash"]);
});

test("shell normalization trims and de-duplicates but preserves order and unknown shells", () => {
  assert.deepEqual(normalizeShells([" zsh ", "bash", "zsh", "", "fish"]), ["zsh", "bash", "fish"]);
});

test("display labels cover every shell, target type, and path mode in both languages", () => {
  assert.equal(shellLabel("powershell5", "en"), "PowerShell 5.1");
  assert.equal(shellLabel("powershell7", "en"), "PowerShell 7");
  assert.equal(shellLabel("power_shell7", "en"), "PowerShell 7");
  assert.equal(shellLabel('"bash"', "en"), "Bash");
  assert.equal(shellLabel('"power_shell5"', "en"), "PowerShell 5.1");
  assert.equal(shellLabel("fish", "en"), "Fish");
  assert.equal(shellLabel("custom", "en"), "custom");
  assert.equal(shellLabel("custom"), "custom");
  assert.equal(shellLabel("", "zh"), "未知 Shell");
  assert.equal(normalizeShellValue('"bash"'), "bash");
  assert.equal(normalizeShellValue('"power_shell5"'), "power_shell5");
  assert.equal(normalizeShellValue(42), "");
  assert.equal(targetTypeLabel("python_script", "en"), "Python script");
  assert.equal(targetTypeLabel("python_script"), "Python script", "default language is English");
  assert.equal(targetTypeLabel("python_script", "zh"), "Python 脚本");
  assert.equal(targetTypeLabel("unknown_type", "en"), "unknown_type");
  assert.equal(pathModeLabel("relative_to_working_directory", "en"), "Relative to working directory");
  assert.equal(pathModeLabel("relative_to_working_directory"), "Relative to working directory");
  assert.equal(pathModeLabel("relative_to_working_directory", "zh"), "相对于工作目录");
  assert.equal(pathModeLabel(null, "en"), "Not recorded");
  assert.equal(pathModeLabel(null), "Not recorded");
  assert.equal(pathModeLabel(null, "zh"), "未记录");
});

test("controlled enum displays are localized and unknown values stay raw", () => {
  assert.equal(pathOriginLabel("gui_file_picker", "en"), "GUI file picker");
  assert.equal(pathOriginLabel("gui_file_picker"), "GUI file picker");
  assert.equal(pathOriginLabel("gui_file_picker", "zh"), "GUI 文件选择器");
  assert.equal(pathOriginLabel("cli_argument", "zh"), "CLI 参数");
  assert.equal(pathOriginLabel("import", "en"), "Import");
  assert.equal(pathOriginLabel("mystery_origin"), "mystery_origin");
  assert.equal(pathOriginLabel(null, "en"), "Not recorded");
  assert.equal(detectionSourceLabel("explicit", "en"), "explicit");
  assert.equal(detectionSourceLabel("parent", "zh"), "父 Shell");
  assert.equal(detectionSourceLabel("shell_env", "en"), "shell environment");
  assert.equal(detectionSourceLabel("login_shell", "zh"), "登录 Shell");
  assert.equal(detectionSourceLabel("installed", "en"), "installed");
  assert.equal(detectionSourceLabel("custom_source"), "custom_source");
  assert.equal(targetTypeLabel("raw_shell_command", "en"), "Raw shell command");
  assert.equal(targetTypeLabel("raw_shell_command", "zh"), "原始 Shell 命令");
  assert.equal(targetTypeLabel("totally_unknown"), "totally_unknown");
  assert.equal(findingCodeLabel("stale", "en"), "Generated file out of date");
  assert.equal(findingCodeLabel("stale", "zh"), "生成文件已过期");
  assert.equal(findingCodeLabel("custom_code"), "custom_code");
  assert.equal(findingCodeLabel("", "zh"), "问题");
});

test("fixed argument rows accept both placeholder spellings and keep literal spaces", () => {
  assert.deepEqual(
    normalizeFixedArgs(["--dry-run", "{{args}}", "{{{{args}}}}", "   ", "two words"]),
    ["--dry-run", "{{args}}", "{{{{args}}}}", "two words"],
  );
  assert.match(fixedArgsPlaceholderHint("en"), /\{\{args\}\}/);
  assert.match(fixedArgsPlaceholderHint("en"), /\{\{\{\{args\}\}\}\}/);
  assert.match(fixedArgsPlaceholderHint("zh"), /\{\{args\}\}/);
  assert.match(fixedArgsPlaceholderHint("zh"), /\{\{\{\{args\}\}\}\}/);
});

test("environment rows round-trip, ignore empty keys, trim keys, and keep values verbatim", () => {
  const rows = environmentToRows({ GIT_PAGER: "cat", " SPACED ": " keep me " });
  assert.deepEqual(rows, [{ key: "GIT_PAGER", value: "cat" }, { key: " SPACED ", value: " keep me " }]);
  assert.deepEqual(rowsToEnvironment([...rows, { key: "  ", value: "ignored" }, { key: "GIT_PAGER", value: "less" }]), {
    GIT_PAGER: "less",
    SPACED: " keep me ",
  });
});

test("external refreshes clear stale success notices but keep actionable warnings", () => {
  const okRun = {
    revision: 3,
    failed: false,
    results: [{
      shell: "bash", status: "ok", error: null, error_code: null,
      generated_path: "/cfg/generated/bash.sh", reload_command: "source '/cfg/generated/bash.sh'",
      loader_installed: true, loader_error_code: null,
    }],
  };
  const success = { attempted: true, skippedReason: null, run: okRun, error: null, errorCode: null };
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(success, "en"), null,
    "a stale 'Saved and synced' success banner is cleared on external refresh");
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(null, "en"), null);

  const partial = {
    attempted: true, skippedReason: null,
    run: {
      revision: 3, failed: true,
      results: [...okRun.results, {
        shell: "zsh", status: "failed", error: "permission denied", error_code: "sync_permission",
        generated_path: "/cfg/generated/zsh.sh", reload_command: "", loader_installed: true, loader_error_code: null,
      }],
    },
    error: null, errorCode: null,
  };
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(partial, "en"), partial,
    "partial-sync warnings remain visible across background refreshes");
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(partial, "zh"), partial);

  const missingLoader = {
    attempted: true, skippedReason: null,
    run: {
      revision: 3, failed: false,
      results: [{ ...okRun.results[0], loader_installed: false, loader_error_code: null }],
    },
    error: null, errorCode: null,
  };
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(missingLoader, "en"), missingLoader,
    "missing-loader warnings remain visible across background refreshes");

  const errored = { attempted: true, skippedReason: null, run: null, error: "io failure", errorCode: "sync_io" };
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(errored, "en"), errored,
    "auto-sync errors remain visible across background refreshes");

  const skipped = { attempted: false, skippedReason: "preflight", run: null, error: null, errorCode: null };
  assert.equal(retainAutoSyncNoticeOnExternalRefresh(skipped, "en"), null);
});

test("sensitive environment filters match the core rule and only mask secret keys", () => {
  for (const key of [
    "PASSWORD", "password", "DB_PASSWORD_FILE", "TOKEN", "access_token", "SECRET",
    "client_secret_id", "API_KEY", "my_api_key", "APIKEY", "XAPIKEYFILE", "TOKENIZER_NAME",
  ]) {
    assert.equal(isSensitiveEnvironmentKey(key), true, `${key} must be treated as sensitive`);
    assert.equal(environmentDisplayValue(key, "SENSITIVE_MARKER"), "***", `${key} must be masked`);
  }
  for (const key of ["FOO", "PAGER", "GIT_PAGER", "MODE", "HOME"]) {
    assert.equal(isSensitiveEnvironmentKey(key), false, `${key} must not be masked`);
    assert.equal(environmentDisplayValue(key, "bar"), "bar", `${key} keeps its value`);
  }
  // Non-ASCII characters are not ASCII-uppercased into a false positive.
  assert.equal(isSensitiveEnvironmentKey("pässword"), false);
  assert.equal(environmentDisplayValue("pässword", "plain"), "plain");
});

test("AliasTable masks sensitive environment values in read-only details", async () => {
  const table = await source("AliasTable");
  assert.ok(table.includes("environmentDisplayValue(key, value)"),
    "the details row must render masked environment values");
  assert.equal(table.includes("<code>{value}</code>"), false,
    "the details row must never render raw environment values");
});

test("finalizeAliasDraft normalizes editable fields while preserving identity and path provenance", () => {
  const finalized = finalizeAliasDraft({
    ...baseAlias(),
    tags: [" git ", "git", "work"],
    shells: [" bash ", "bash", "zsh"],
    fixed_args: ["status", "  "],
  });
  assert.deepEqual(finalized.tags, ["git", "work"]);
  assert.deepEqual(finalized.shells, ["bash", "zsh"]);
  assert.deepEqual(finalized.fixed_args, ["status"]);
  assert.equal(finalized.id, "11111111-1111-1111-1111-111111111111");
  assert.equal(finalized.revision, 7);
  assert.equal(finalized.path_mode, "relative_to_working_directory");
  assert.equal(finalized.path_origin, "cli_argument");
});

test("draft validation rejects bad names, missing targets, empty shells, and raw shell commands", () => {
  // baseAlias() uses a Windows working directory, so pin the platform instead
  // of relying on the host detected by detectPathPlatform().
  const windows = { platform: "windows" as const };
  assert.deepEqual(validateAliasDraft(baseAlias(), "en", windows), []);
  assert.match(validateAliasDraft({ ...baseAlias(), name: "" }, "en", windows).join(" "), /Name must start/);
  assert.match(validateAliasDraft({ ...baseAlias(), name: "bad name" }, "en", windows).join(" "), /Name must start/);
  assert.match(validateAliasDraft({ ...baseAlias(), executable: "  " }, "en", windows).join(" "), /required/);
  assert.match(validateAliasDraft({ ...baseAlias(), shells: [] }, "en", windows).join(" "), /at least one shell/);
  assert.match(validateAliasDraft({ ...baseAlias(), target_type: "raw_shell_command" }, "en", windows).join(" "), /not supported/);
  assert.match(validateAliasDraft({ ...baseAlias(), name: "" }, "zh", windows).join(" "), /名称必须/);
  assert.match(validateAliasDraft({ ...baseAlias(), shells: [] }, "zh", windows).join(" "), /至少选择一个 Shell/);
});

test("preview args wrap a finalized alias without writing anything", () => {
  const args = previewAliasArgs({ ...baseAlias(), fixed_args: ["status", ""] });
  assert.deepEqual(Object.keys(args), ["alias"]);
  assert.deepEqual(args.alias.fixed_args, ["status"]);
  assert.equal(args.alias.id, "11111111-1111-1111-1111-111111111111");
});

test("preview response normalization is defensive about malformed payloads", () => {
  assert.deepEqual(normalizePreviewSnippets(null), []);
  assert.deepEqual(
    normalizePreviewSnippets([{ shell: "bash", content: "alias gs='git status'", error: null }, { shell: "zsh", error: "boom" }, "nope"]),
    [
      { shell: "bash", content: "alias gs='git status'", error: null },
      { shell: "zsh", content: "", error: "boom" },
    ],
  );
});

test("only the latest preview response is rendered", () => {
  const stale = [{ shell: "bash", content: "old", error: null }];
  const latest = [{ shell: "bash", content: "new", error: null }];
  assert.equal(latestPreviewResponse(3, 2, stale), null);
  assert.deepEqual(latestPreviewResponse(3, 3, latest), latest);
});

// ── import helpers ────────────────────────────────────────────────

test("import accepts only json and toml filenames and sends content plus filename", () => {
  assert.equal(isImportableFilename("aliases.json"), true);
  assert.equal(isImportableFilename("ALIASES.TOML"), true);
  assert.equal(isImportableFilename("aliases.yaml"), false);
  assert.deepEqual(importContentArgs("[]", "aliases.json"), { content: "[]", filename: "aliases.json" });
});

test("import report normalization and counts handle missing fields and reasons", () => {
  const emptyAutoSync = {
    attempted: false,
    skippedReason: null,
    run: null,
    error: null,
    errorCode: null,
  };
  assert.deepEqual(normalizeImportReport(null), {
    imported: [],
    skipped: [],
    warnings: [],
    unsupported: [],
    auto_sync: emptyAutoSync,
  });
  const report = normalizeImportReport({
    imported: ["gui-import-test"],
    skipped: ["INVALID NAME WITH SPACES: invalid name"],
    warnings: ["shell alias rewritten"],
    unsupported: ["raw_shell_command"],
    extra: true,
  });
  assert.deepEqual(report, {
    imported: ["gui-import-test"],
    skipped: ["INVALID NAME WITH SPACES: invalid name"],
    warnings: ["shell alias rewritten"],
    unsupported: ["raw_shell_command"],
    auto_sync: emptyAutoSync,
  });
  assert.deepEqual(importReportCounts(report), { imported: 1, skipped: 1, warnings: 1, unsupported: 1 });
  assert.deepEqual(toStringList(["a", 1, "", "b"]), ["a", "b"]);
});

test("skipped import names are paired with inline or warning reasons", () => {
  const report = normalizeImportReport({
    skipped: ["INVALID NAME WITH SPACES: invalid name", "duplicate"],
    warnings: ["duplicate: name already exists", "unrelated warning"],
  });
  assert.deepEqual(importSkipEntries(report, "en"), [
    { name: "INVALID NAME WITH SPACES", reason: "invalid name" },
    { name: "duplicate", reason: "duplicate: name already exists" },
  ]);
  assert.deepEqual(importSkipEntries(normalizeImportReport({ skipped: ["mystery"] }), "en"), [
    { name: "mystery", reason: null },
  ]);
});

test("import skip reasons parse backend prefixes without short-name collisions", () => {
  const collision = normalizeImportReport({
    skipped: ["gs", "gst"],
    warnings: ["name conflict skipped: gst"],
  });
  assert.deepEqual(importSkipEntries(collision, "en"), [
    { name: "gs", reason: null },
    { name: "gst", reason: "name conflict" },
  ]);
  const prefixed = normalizeImportReport({
    skipped: ["bad name", "chain"],
    warnings: [
      "invalid alias rejected: bad name (name is reserved)",
      "relative path requires a selected base directory: chain",
    ],
  });
  assert.deepEqual(importSkipEntries(prefixed, "en"), [
    { name: "bad name", reason: "name is reserved" },
    { name: "chain", reason: "relative path requires a selected base directory" },
  ]);
});

// ── doctor helpers ────────────────────────────────────────────────

test("doctor findings normalize severity, shell, action, and detail defensively", () => {
  const findings = normalizeDoctorFindings([
    { shell: "powershell7", severity: "WARNING", code: "generated_missing", message: "missing", action: "sync", detail: "detail" },
    { code: "global" },
    "nope",
  ]);
  assert.equal(findings.length, 2);
  assert.deepEqual(findings[0], {
    shell: "powershell7", severity: "warning", code: "generated_missing", message: "missing", action: "sync", detail: "detail",
  });
  assert.deepEqual(findings[1], { shell: null, severity: "info", code: "global", message: "", action: null, detail: null });
  assert.deepEqual(severityCounts(findings), { warning: 1, info: 1 });
  assert.deepEqual(orderedSeverities({ info: 1, warning: 2, error: 1 }), ["error", "warning", "info"]);
});

test("known doctor codes use localized copy and unknown codes fall back to backend text", () => {
  const finding = normalizeDoctorFindings([
    { code: "generated_missing", severity: "warning", message: "生成文件缺失", action: "执行同步" },
  ])[0];
  const knownEn = doctorFindingText(finding, "en");
  assert.equal(knownEn.title, "Generated file missing");
  assert.doesNotMatch(knownEn.message, /[一-鿿]/);
  assert.doesNotMatch(knownEn.action ?? "", /[一-鿿]/);
  const knownZh = doctorFindingText(finding, "zh");
  assert.equal(knownZh.title, "生成文件缺失");
  assert.match(knownZh.message, /[一-鿿]/);
  assert.match(knownZh.action ?? "", /[一-鿿]/);
  assert.equal(doctorFindingText(finding).title, "Generated file missing", "default language is English");

  const unknown = doctorFindingText(normalizeDoctorFindings([
    { code: "custom_code", severity: "info", message: "backend text", action: "backend action" },
  ])[0], "en");
  assert.deepEqual(unknown, { title: "custom_code", message: "backend text", action: "backend action" });
  const unknownZh = doctorFindingText(normalizeDoctorFindings([
    { code: "custom_code", severity: "info", message: "backend text", action: "backend action" },
  ])[0], "zh");
  assert.equal(unknownZh.message, "backend text", "backend text stays the fallback");
  for (const code of ["database_missing", "generated_missing", "generated_unreadable", "generated_modified", "sync_failed", "loader_missing", "loader_unsupported", "stale", "unreliable_filesystem", "render_failed"]) {
    const mappedEn = doctorFindingText(normalizeDoctorFindings([{ code, severity: "warning", message: "中文", action: "中文" }])[0], "en");
    const mappedZh = doctorFindingText(normalizeDoctorFindings([{ code, severity: "warning", message: "中文", action: "中文" }])[0], "zh");
    assert.doesNotMatch(`${mappedEn.title} ${mappedEn.message} ${mappedEn.action ?? ""}`, /[一-鿿]/, `unmapped English copy for ${code}`);
    assert.match(`${mappedZh.title} ${mappedZh.message} ${mappedZh.action ?? ""}`, /[一-鿿]/, `unmapped Chinese copy for ${code}`);
  }
});

test("overridden definitions keep metadata only and never expose captured definition text", () => {
  const entries = normalizeOverriddenDefinitions([
    { name: "old", shell: '"bash"', definition_kind: "function", original_definition: "alias old='tool'", recovery_text: "alias old='tool'", definition: "function old { tool }", recoverable: true, captured_at: "2026-01-01" },
    { name: "other", shell: '"power_shell7"', definition: "alias other='x'", recoverable: "true" },
    { name: "none", shell: 42 },
    null,
  ]);
  assert.equal(entries.length, 3);
  assert.equal(entries[0].shell, "bash");
  assert.equal(entries[1].shell, "power_shell7");
  assert.equal(entries[2].shell, "");
  assert.equal("original_definition" in entries[0], false);
  assert.equal("recovery_text" in entries[0], false);
  assert.equal("definition" in entries[0], false);
  assert.equal(entries[1].recoverable, true);
  assert.equal(entries[2].recoverable, false);
  assert.equal(overrideSummary(entries[0], "en"), "old (Bash)");
  assert.equal(overrideSummary(entries[2], "en"), "none (unknown shell)");
  assert.equal(overrideSummary(entries[2], "zh"), "none (未知 Shell)");
  const metadata = overrideMetadataText(entries[0], "en");
  assert.match(metadata, /name: old/);
  assert.match(metadata, /shell: bash/);
  assert.match(metadata, /kind: function/);
  assert.match(metadata, /recoverable: true/);
  assert.match(metadata, /captured_at: 2026-01-01/);
  assert.doesNotMatch(metadata, /alias old='tool'/);
  assert.doesNotMatch(metadata, /function old \{ tool \}/);
  const metadataZh = overrideMetadataText(entries[0], "zh");
  assert.match(metadataZh, /名称: old/);
  assert.match(metadataZh, /可恢复: true/);
  assert.match(metadataZh, /捕获时间: 2026-01-01/);
  const unnamed = normalizeOverriddenDefinitions([{ shell: "bash" }])[0];
  assert.equal(unnamed.name, "");
  assert.equal(overrideSummary(unnamed, "en"), "(unnamed) (Bash)");
  assert.equal(overrideSummary(unnamed), "(unnamed) (Bash)");
  assert.equal(overrideSummary(unnamed, "zh"), "（未命名） (Bash)");
  assert.match(overrideMetadataText(unnamed, "en"), /name: \(unnamed\)/);
});

test("manual-only boundary is explicit about profile, policy, and shell restart limits in both languages", () => {
  const boundaryEn = manualOnlyBoundary("en");
  assert.match(boundaryEn, /Doctor is read-only/);
  assert.match(boundaryEn, /never bypasses ExecutionPolicy or restarts your shell/);
  assert.match(boundaryEn, /marked Alias Manager block/);
  assert.match(boundaryEn, /leave the rest of the profile untouched/);
  const boundaryZh = manualOnlyBoundary("zh");
  assert.match(boundaryZh, /诊断是只读的/);
  assert.match(boundaryZh, /ExecutionPolicy/);
  assert.match(boundaryZh, /标记为 Alias Manager 的区块/);
});

// ── settings helpers ──────────────────────────────────────────────

test("settings normalization supplies safe defaults", () => {
  assert.deepEqual(normalizeSettings(null), {
    config_directory: "",
    default_shell: "bash",
    backup_keep: 10,
    log_keep: 10,
    allow_relative_paths: false,
    language: "en",
    auto_sync: true,
  });
  assert.deepEqual(normalizeSettings({ config_directory: "/tmp", default_shell: "zsh", backup_keep: 3.9, log_keep: -1, allow_relative_paths: true }), {
    config_directory: "/tmp",
    default_shell: "zsh",
    backup_keep: 3,
    log_keep: 10,
    allow_relative_paths: true,
    language: "en",
    auto_sync: true,
  });
  assert.equal(normalizeSettings({ auto_sync: false }).auto_sync, false);
  assert.equal(normalizeSettings({ language: "zh" }).language, "zh");
  assert.equal(normalizeSettings({ language: "fr" }).language, "en", "unknown languages fall back to English");
});

test("settings validation keeps drafts on invalid directories, counts, and shells", () => {
  const valid = normalizeSettings({ config_directory: "/tmp", default_shell: "zsh", backup_keep: 3, log_keep: 4 });
  assert.deepEqual(settingsValidation(valid), []);
  assert.match(settingsValidation({ ...valid, config_directory: " " }, "en").join(" "), /Config directory/);
  assert.match(settingsValidation({ ...valid, backup_keep: -1 }, "en").join(" "), /Backup keep/);
  assert.match(settingsValidation({ ...valid, log_keep: 1.5 }, "en").join(" "), /Log keep/);
  assert.match(settingsValidation({ ...valid, default_shell: "fish" }, "en").join(" "), /default shell/);
  assert.match(settingsValidation({ ...valid, config_directory: " " }, "zh").join(" "), /配置目录/);
  assert.match(settingsValidation({ ...valid, backup_keep: -1 }, "zh").join(" "), /备份保留数/);
});

test("parseKeepCount floors valid values and falls back for blanks and negatives", () => {
  assert.equal(parseKeepCount(" 5 "), 5);
  assert.equal(parseKeepCount("3.8"), 3);
  assert.equal(parseKeepCount("", 7), 7);
  assert.equal(parseKeepCount("-2", 9), 9);
  assert.equal(parseKeepCount("abc", 4), 4);
});

test("keep-count inputs preserve the previous value when blank or invalid", () => {
  assert.equal(parseKeepCountInput("", 4), 4);
  assert.equal(parseKeepCountInput("  ", 4), 4);
  assert.equal(parseKeepCountInput("-1", 4), 4);
  assert.equal(parseKeepCountInput("0", 4), 0);
  assert.equal(parseKeepCountInput("6.9", 4), 6);
});

test("settingsDirty detects changes field by field", () => {
  const loaded = normalizeSettings({ config_directory: "/tmp", default_shell: "bash", backup_keep: 3, log_keep: 4 });
  assert.equal(settingsDirty(loaded, { ...loaded }), false);
  assert.equal(settingsDirty(loaded, { ...loaded, default_shell: "zsh" }), true);
  assert.equal(settingsDirty(loaded, { ...loaded, allow_relative_paths: true }), true);
  assert.equal(settingsDirty(loaded, { ...loaded, auto_sync: false }), true);
  assert.equal(settingsDirty(loaded, { ...loaded, language: "zh" }), true);
});

test("M-06: uninstall summary rows collapse identical duplicate loader lines", async () => {
  const loaders = [
    { shells: ["bash"], target: "/home/u/.bashrc", state: "missing", willRemoveBlock: false, willBackup: false, backupDir: "/home/u/backups/rc" },
    { shells: ["bash"], target: "/cfg/.bashrc", state: "missing", willRemoveBlock: false, willBackup: false, backupDir: "/cfg/backups/rc" },
    { shells: ["bash"], target: "/home/u/.bashrc", state: "present", willRemoveBlock: true, willBackup: true, backupDir: "/home/u/backups/rc" },
    { shells: ["zsh"], target: "/home/u/.zshrc", state: "missing", willRemoveBlock: false, willBackup: false, backupDir: "/home/u/backups/rc" },
  ];
  assert.deepEqual(
    dedupeUninstallLoaderSummaries(loaders).map((loader) => `${loader.shells.join(",")}:${loader.state}`),
    ["bash:missing", "bash:present", "zsh:missing"],
  );
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes("dedupeUninstallLoaderSummaries(impact.loaders)"));
  assert.ok(uninstall.includes("impact.loaders.map((loader, index) => ("),
    "Technical details still lists every profile path");
  assert.equal(t("en", "uninstall.retainedBackups.empty"), "No backup directories found; existing backups are never deleted.");
  assert.equal(t("zh", "uninstall.retainedBackups.empty"), "未找到备份目录；现有备份永远不会被删除。");
});

test("M-04: footer health mirrors the startup banner state", () => {
  assert.equal(footerShellHealth(null), null);
  const base = { firstRun: false, autoSync: true, shells: [], invalidEnabled: [], newlyDetected: [] };
  assert.deepEqual(footerShellHealth(base), { state: "ready" });
  assert.deepEqual(footerShellHealth({ ...base, firstRun: true }), { state: "not-configured" });
  assert.deepEqual(footerShellHealth({ ...base, invalidEnabled: ["bash"] }), { state: "issues", count: 1 });
  assert.deepEqual(footerShellHealth({ ...base, invalidEnabled: ["bash", "zsh"] }), { state: "issues", count: 2 });
  const disabled = normalizeShellStatuses([
    { shell: "bash", detected: true, enabled: false, loader_status: "missing", source: "path", wsl: false },
  ]);
  assert.deepEqual(footerShellHealth({ ...base, shells: disabled }), { state: "not-configured" });
  const enabled = normalizeShellStatuses([
    { shell: "bash", detected: true, enabled: true, loader_status: "installed", source: "path", wsl: false },
  ]);
  assert.deepEqual(footerShellHealth({ ...base, shells: enabled }), { state: "ready" });
  // An issue outranks the "all disabled" check so a broken enabled shell is visible.
  assert.deepEqual(
    footerShellHealth({ ...base, shells: disabled, invalidEnabled: ["bash"] }),
    { state: "issues", count: 1 },
  );
  assert.equal(footerShellHealthLabel({ state: "ready" }, "en"), "Shells ready");
  assert.equal(footerShellHealthLabel({ state: "not-configured" }, "en"), "Not configured");
  assert.equal(footerShellHealthLabel({ state: "issues", count: 1 }, "en"), "1 issue");
  assert.equal(footerShellHealthLabel({ state: "issues", count: 2 }, "en"), "2 issues");
  assert.equal(footerShellHealthLabel({ state: "issues", count: 3 }, "zh"), "3 个问题");
});

test("M-01: settingsPatch submits only dirty fields so external config edits survive", () => {
  const loaded = normalizeSettings({ config_directory: "/tmp", default_shell: "bash", backup_keep: 3, log_keep: 4, language: "zh", auto_sync: true });
  assert.deepEqual(settingsPatch(loaded, { ...loaded }), {});
  // Simulates the X-02 scenario: the draft only changed auto_sync while the
  // CLI changed language to en; language must not be part of the save request.
  const externalLanguage = normalizeSettings({ ...loaded, language: "en" });
  assert.deepEqual(settingsPatch(loaded, { ...loaded, auto_sync: false }), { auto_sync: false });
  assert.deepEqual(settingsPatch(externalLanguage, { ...externalLanguage, auto_sync: false }), { auto_sync: false });
  // Editing several fields includes exactly those fields.
  assert.deepEqual(
    settingsPatch(loaded, { ...loaded, default_shell: "zsh", backup_keep: 5, allow_relative_paths: true }),
    { default_shell: "zsh", backup_keep: 5, allow_relative_paths: true },
  );
  // The read-only config directory is never part of a save patch.
  assert.deepEqual(settingsPatch(loaded, { ...loaded, config_directory: "/elsewhere" }), {});
});

test("M-01 fix: language-only save rebases the draft onto the returned config", async () => {
  const loaded = normalizeSettings({
    config_directory: "/tmp", default_shell: "bash", backup_keep: 3, log_keep: 4, language: "zh", auto_sync: true,
  });
  const draft = { ...loaded, auto_sync: false };
  // The language save re-reads config.toml and sees an external log_keep edit.
  // On-disk auto_sync is still true (the draft change is unsaved); the
  // returned config carries the external log_keep and the new language.
  const stored = normalizeSettings({ ...loaded, language: "en", log_keep: 9 });
  const dirtyBefore = settingsPatch(loaded, draft);
  assert.deepEqual(dirtyBefore, { auto_sync: false });
  const rebased = rebaseDraftAfterLanguageSave(stored, dirtyBefore);
  assert.equal(rebased.language, "en", "language follows the stored config");
  assert.equal(rebased.log_keep, 9, "untouched fields adopt the external value");
  assert.equal(rebased.auto_sync, false, "dirty fields survive the rebase");
  // After rebasing, the next save patch contains only the user's dirty field;
  // the external log_keep/language changes are not re-sent.
  assert.deepEqual(settingsPatch(stored, rebased), { auto_sync: false });

  const settings = await source("SettingsPanel");
  assert.ok(settings.includes("const dirtyBeforeLanguageSave = draft ? settingsPatch(loaded, draft) : {};"));
  assert.ok(settings.includes("setLoaded({ ...stored });"));
  assert.ok(settings.includes("setDraft(rebaseDraftAfterLanguageSave(stored, dirtyBeforeLanguageSave));"));
  assert.equal(settings.includes("setDraft((current) => (current ? { ...current, language: stored.language } : current))"), false,
    "the old language-only draft merge left stale untouched fields dirty");
  const externalLocalized = await source("SettingsPanel");
  assert.ok(externalLocalized.includes("rebaseDraftAfterLanguageSave"));
});

test("settings language applies immediately and persists without marking the editor dirty", async () => {
  const settings = await source("SettingsPanel");
  assert.match(settings, /const changeLanguage = async \(value: string\) => \{/);
  // The live UI switches at once and only the language is persisted against the loaded baseline.
  assert.match(settings, /setDraft\(\(current\) => \(current \? \{ \.\.\.current, language: next \} : current\)\)/);
  assert.match(settings, /setLanguage\(next\)/);
  assert.match(settings, /tauriInvoke\("config_save", \{ settings: \{ language: next \} \}\)/);
  assert.match(settings, /setLoaded\(\{ \.\.\.stored \}\)/);
  // Cancel restores the persisted language; a failed language save reverts and reports.
  assert.match(settings, /setLanguage\(loaded\.language\)/);
  assert.match(settings, /setLanguage\(stored\.language\)/);
  assert.match(settings, /settings\.languageChangedFailed/);
  assert.match(settings, /LANGUAGES\.map/);
});

// ── uninstall helpers ─────────────────────────────────────────────

test("uninstall risk summaries distinguish retain and purge while protecting targets", () => {
  const retain = uninstallRiskSummary(false, "en");
  const purge = uninstallRiskSummary(true, "en");
  assert.ok(retain.kept.some((item) => /Your aliases/.test(item)));
  assert.ok(retain.removed.some((item) => /Alias Manager block/.test(item)));
  assert.ok(purge.removed.some((item) => /Your aliases/.test(item)));
  assert.ok(purge.removed.some((item) => /Generated shell files/.test(item)));
  assert.ok(purge.kept.some((item) => /Settings and backups/.test(item)),
    "M-16: purge impact must list settings/backups as kept like the result page");
  assert.ok(![...retain.kept, ...retain.removed, ...purge.kept, ...purge.removed].some((item) => /aliases\.db|operation\.journal|\.lock/.test(item)),
    "risk lists use user language, never implementation file names");
  assert.ok(retain.protected.join(" ").includes("never deleted"));
  assert.ok(purge.protected.join(" ").includes("never deleted"));
  assert.notDeepEqual(retain, purge);
  const retainZh = uninstallRiskSummary(false, "zh");
  const purgeZh = uninstallRiskSummary(true, "zh");
  assert.ok(purgeZh.kept.some((item) => /设置和备份/.test(item)));
  assert.ok(retainZh.kept.some((item) => /你的别名/.test(item)));
  assert.ok(retainZh.removed.some((item) => /加载器片段/.test(item)));
  assert.ok(purgeZh.protected.join(" ").includes("绝不会被删除"));
  assert.ok(retainZh.kept.every((item) => /[一-鿿]/.test(item)));
});

test("uninstall preview normalization reports loader blocks, purge deletions, retained backups and blockers", () => {
  const plan = normalizeUninstallPreview({
    mode: "purge",
    loaders: [
      { shells: ["bash", "zsh"], target: "/home/u/.bashrc", state: "shared", willRemoveBlock: true, willBackup: true, backupDir: "/home/u/backups/rc" },
      { shells: ["powershell7"], target: "/home/u/profile.ps1", state: "unsafe", willRemoveBlock: false, willBackup: false, backupDir: null },
    ],
    generatedFiles: ["/cfg/generated/bash.sh"],
    database: "/cfg/aliases.db",
    databaseExists: true,
    journal: "/cfg/operation.journal",
    journalExists: true,
    purgeDeletions: ["/cfg/generated/bash.sh", "/cfg/aliases.db", "/cfg/operation.journal"],
    retainedDataFiles: [],
    retainedBackups: ["/cfg/backups/db"],
    configFile: "/cfg/config.toml",
    configExists: true,
    configRetained: true,
    backupKeep: 10,
    targetFilesNeverDeleted: true,
    warnings: [{ code: "loader_shared_path", shell: "bash, zsh", path: "/home/u/.bashrc", detail: "shared" }],
    blockers: [{ code: "loader_unsafe", shell: "powershell7", path: "/home/u/profile.ps1", detail: "bad markers" }],
    canApply: false,
  });
  assert.equal(plan.mode, "purge");
  assert.equal(plan.loaders.length, 2);
  assert.equal(plan.loaders[0].willBackup, true);
  assert.equal(plan.purgeDeletions.length, 3);
  assert.deepEqual(plan.retainedDataFiles, []);
  assert.deepEqual(plan.retainedBackups, ["/cfg/backups/db"]);
  assert.equal(plan.targetFilesNeverDeleted, true);
  assert.equal(plan.canApply, false);
  assert.equal(plan.blockers[0].code, "loader_unsafe");
  assert.equal(plan.warnings[0].code, "loader_shared_path");

  const fallback = normalizeUninstallPreview(null);
  assert.equal(fallback.mode, "retain");
  assert.deepEqual(fallback.loaders, []);
  assert.equal(fallback.canApply, true);
  assert.equal(fallback.configRetained, true);
  assert.equal(fallback.targetFilesNeverDeleted, true);

  // Legacy payloads without `retainedDataFiles` keep the old derivation.
  const retain = normalizeUninstallPreview({ mode: "retain", generatedFiles: ["/cfg/generated/bash.sh"], database: "/cfg/aliases.db", databaseExists: true, journal: "/cfg/operation.journal", journalExists: false });
  assert.deepEqual(uninstallRetainedDataFiles(retain), ["/cfg/generated/bash.sh", "/cfg/aliases.db"]);

  // Core plan data wins when present, so the database open lock is listed
  // exactly as TUI/CLI/headless report it.
  const retainWithLock = normalizeUninstallPreview({
    mode: "retain",
    generatedFiles: ["/cfg/generated/bash.sh"],
    database: "/cfg/aliases.db",
    databaseExists: true,
    journal: "/cfg/operation.journal",
    journalExists: true,
    retainedDataFiles: ["/cfg/generated/bash.sh", "/cfg/aliases.db", "/cfg/aliases.db.open.lock", "/cfg/operation.journal"],
  });
  assert.deepEqual(retainWithLock.retainedDataFiles, [
    "/cfg/generated/bash.sh",
    "/cfg/aliases.db",
    "/cfg/aliases.db.open.lock",
    "/cfg/operation.journal",
  ]);
  assert.deepEqual(uninstallRetainedDataFiles(retainWithLock), [
    "/cfg/generated/bash.sh",
    "/cfg/aliases.db",
    "/cfg/aliases.db.open.lock",
    "/cfg/operation.journal",
  ]);
  assert.ok(uninstallRetainedDataFiles(retainWithLock).includes("/cfg/aliases.db.open.lock"));

  assert.equal(uninstallLoaderStateLabel("missing", "en"), "no Alias Manager block (nothing to remove)");
  assert.equal(uninstallLoaderStateLabel("present", "zh"), "将移除 Alias Manager 片段");
  assert.equal(uninstallLoaderStateLabel("shared", "en"), "shared profile — block removed once");
  assert.equal(uninstallLoaderStateLabel("unsafe", "zh"), "已阻止：标记格式错误");
  assert.equal(uninstallLoaderStateLabel("unreadable", "en"), "blocked: profile unreadable");
  assert.match(uninstallIssueText({ code: "loader_unsafe", shell: "bash", path: "/p", detail: "" }, "en"), /Unsafe markers/);
  assert.match(uninstallIssueText({ code: "loader_unreadable", shell: null, path: "/p", detail: "bad utf8" }, "en"), /cannot be read/);
  assert.match(uninstallIssueText({ code: "loader_shared_path", shell: "bash, zsh", path: "/p", detail: "" }, "zh"), /共享配置文件/);
  assert.match(uninstallIssueText({ code: "config_invalid", shell: null, path: "/cfg/config.toml", detail: "parse" }, "en"), /config.toml/);
  assert.match(uninstallIssueText({ code: "other", shell: null, path: null, detail: "detail" }, "en"), /other: detail/);
});

test("uninstall outcome copy is localized and matches the retain/purge contract", () => {
  const retainEn = uninstallOutcomeText(false, "en");
  const purgeEn = uninstallOutcomeText(true, "en");
  assert.match(retainEn, /Removed shell integration/);
  assert.match(retainEn, /Aliases, generated files, settings, backups/);
  assert.match(purgeEn, /Removed shell integration/);
  assert.match(purgeEn, /aliases and operation history/);
  assert.match(purgeEn, /Settings, backups and referenced target files were kept/);
  for (const text of [retainEn, purgeEn]) {
    assert.doesNotMatch(text, /aliases\.db|operation\.journal|\.lock|config\.toml/,
      "uninstall result copy must not leak implementation file names (N-02)");
  }
  assert.doesNotMatch(retainEn, /shim/i);
  assert.doesNotMatch(purgeEn, /shim|owned backup/i);
  assert.doesNotMatch(retainEn, /[一-鿿]/);
  assert.doesNotMatch(purgeEn, /[一-鿿]/);
  const retainZh = uninstallOutcomeText(false, "zh");
  const purgeZh = uninstallOutcomeText(true, "zh");
  assert.match(retainZh, /已移除 Shell 集成/);
  assert.match(purgeZh, /已移除 Shell 集成/);
  assert.match(purgeZh, /别名/);
  assert.match(purgeZh, /设置、备份和被引用的目标文件均已保留/);
  assert.doesNotMatch(retainZh, /aliases\.db|operation\.journal|\.lock/);
  assert.doesNotMatch(purgeZh, /aliases\.db|operation\.journal|\.lock/);
  assert.doesNotMatch(retainZh, /应用垫片/);
  assert.doesNotMatch(purgeZh, /应用垫片/);
  assert.doesNotMatch(purgeZh, /Referenced target files/);
  assert.doesNotMatch(uninstallOutcomeText(false), /[一-鿿]/, "default language is English");
  assert.doesNotMatch(uninstallOutcomeText(true), /[一-鿿]/, "default language is English");
});

// ── component source contracts ────────────────────────────────────

async function source(name: string): Promise<string> {
  return readFile(new URL(`./components/${name}.tsx`, import.meta.url), "utf8");
}

test("AliasWizard exposes complete create/edit fields, preview, and draft-preserving errors", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    'value={draft.name}', "target_type", "TARGET_TYPES", "SHELLS", "pass_args",
    "wizard.fixedArgumentAria", "wizard.addArgument", "wizard.envKeyAria", "wizard.addVariable",
    "working_directory", "TagInput", "wizard.showAdvanced", "preview_alias", "previewAliasArgs",
    "normalizePreviewSnippets", "latestPreviewResponse", "previewToken", "invalidatePreview",
    "nameRef", "common.cancel", "wizard.saveAlias", "wizard.saveChanges", "wizard.unableToSave",
    "role=\"alert\"", "disabled={saving}",
    // The form now lives in a centered modal dialog with shared focus handling.
    'from "./Modal"', "<Modal", 'labelledBy="alias-wizard-title"', "busy={saving}",
    "initialFocusRef={nameRef}", "onRequestClose={handleRequestClose}", "ModalHeader", "ModalFooter",
    'className="form-section"', "form-section-collapsible", "wizard.sectionBasics",
    "wizard.sectionBehavior", "wizard.sectionAdvanced", "wizard.sectionPreview",
  ]) {
    assert.ok(wizard.includes(fragment), `wizard is missing ${fragment}`);
  }
  assert.equal(wizard.includes("raw_shell_command"), false);
  const modal = await source("Modal");
  for (const fragment of [
    'role={role}', 'aria-modal="true"', "aria-labelledby={labelledBy}", "aria-describedby={describedBy}",
    'document.addEventListener("keydown", onKeyDown)', "resolveFocusTrapIndex", "isImeComposing(event)",
    'event.key === "Escape"', "if (busyRef.current) return;", "isolateBackground", "restoreBackground();",
    "opener?.isConnected", "opener.focus()", "focusable[targetIndex]?.focus()", "tabIndex={-1}",
  ]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
  assert.equal(/dangerouslySetInnerHTML|eval\(|new Function/.test(wizard), false);
});

test("AliasTable renders the five-column layout, details sheet, switch and action menu", async () => {
  const table = await source("AliasTable");
  for (const header of ["table.name", "table.description", "table.tags", "table.status", "table.actions"]) {
    assert.ok(table.includes(`t("${header}")`), `table is missing ${header}`);
  }
  // Target is a secondary line under the name instead of its own column.
  assert.equal(table.includes('t("table.targetType")'), false, "target type must not be a main-table column");
  assert.equal(table.includes('t("table.shells")'), false, "shells must not be a main-table column");
  assert.equal(table.includes("col-details"), false, "the overlapping Details column is removed");
  assert.equal(table.includes("btn-details"), false, "details open from the row/name, not a text button");
  for (const fragment of [
    "title={alias.description}", "table-scroll", "alias.shells.map", "alias.enabled",
    "t(\"table.target\")", "pathModeLabel", "working_directory", "environment", "fixed_args",
    'role="region"', 'aria-label={t("table.scrollRegion")}', "tabIndex={0}",
    't("detail.targetType")', 't("detail.shells")',
    'from "./Modal"', "AliasDetailsSheet", 'variant="sheet"', 'className="alias-name-button"',
    'alias-name-chevron', "TAG_PREVIEW_LIMIT", "tag-chip-more", "environmentDisplayValue",
    'from "./Switch"', "<Switch", 'from "./Menu"', "<Menu", "row-action-edit",
    't("table.enabledSwitchAria"', 't("table.rowMenuAria"', 't("table.tagsOverflowAria"',
  ]) {
    assert.ok(table.includes(fragment), `table is missing ${fragment}`);
  }
  const confirm = await source("ConfirmDialog");
  for (const fragment of ['role="alertdialog"', "initialFocusRef={cancelRef}", "onRequestClose={onCancel}", "btn-danger btn-danger-solid", "busy || undefined"]) {
    assert.ok(confirm.includes(fragment), `ConfirmDialog is missing ${fragment}`);
  }
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of ['t("table.deleteTitle"', 't("table.deleteBody"', 't("table.deleteConfirm"', "ConfirmDialog", "<ConfirmDialog"]) {
    assert.ok(app.includes(fragment), `App delete confirmation is missing ${fragment}`);
  }
  for (const removed of ["colSpan={7}", "pendingDeleteId", "confirmDeleteDisabled", "table.deleteArming", "DeleteArming"]) {
    assert.equal(table.includes(removed), false, `table still renders the removed inline delete flow: ${removed}`);
  }
});

test("DoctorPanel scans overrides and copies desensitized metadata only", async () => {
  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "doctor_status", "scan_overrides", "severityCounts", "orderedSeverities",
    "navigator.clipboard.writeText", "doctor.copyMetadata", "doctor.copySuggestion",
    "manualOnlyBoundary", "doctorFindingText", "findingCodeLabel", "overrideMetadataText",
    "text.message", "text.action", "finding.detail", "recoverable", "copyError", "title={finding.code}",
  ]) {
    assert.ok(doctor.includes(fragment), `doctor is missing ${fragment}`);
  }
  assert.equal(doctor.includes("overridden_definitions"), false);
  assert.equal(/original_definition|recovery_text|entry\.definition\b/.test(doctor), false);
  assert.match(doctor, /setCopyError\(localized\(\(_lang, translate\) => translate\("doctor\.copyFailed"/);
  assert.equal(/setError\(t\("doctor\.copyFailed"/.test(doctor), false, "copy errors must not be treated as load errors");
  assert.equal(/eval\(|new Function|child_process/.test(doctor), false);
});

test("ImportDialog uses a real file picker and content commands without persistence before confirm", async () => {
  const importer = await source("ImportPanel");
  for (const fragment of [
    'type="file"', 'id="import-file-input"', 'accept=".json,.toml"', "selected.text()", "import_preview_content",
    "import_confirm_content", "importContentArgs", "importReportView", "onImported",
    "import.importButton", "import.previewOnly", "common.cancel", "import.imported", "import.skipped", "import.warnings", "import.unsupported",
    'disabled={busy === "confirm"}', 'aria-busy={busy === "confirm"}',
    // Three-step dialog: choose file -> review report -> result.
    'from "./Modal"', "<Modal", 'labelledBy="import-dialog-title"', "ModalHeader", "ModalFooter",
    'testId="import-dialog"', 'className="step-indicator"', "import.stepChoose", "import.stepReview", "import.stepDone",
    "import.dialogTitle", "import.dialogSubtitle", "import.readyToImport", "import.doneTitle",
    "import.importedCount", "import.skippedCount", "import.warningsCount", "import.unsupportedCount",
    "Badge",
  ]) {
    assert.ok(importer.includes(fragment), `import panel is missing ${fragment}`);
  }
  assert.ok(importer.indexOf("import_preview_content") < importer.indexOf("import_confirm_content"));
  const cancelStart = importer.indexOf("onClick={close}");
  const cancelButton = importer.slice(importer.lastIndexOf("<button", cancelStart), importer.indexOf("</button>", cancelStart));
  assert.ok(cancelButton.includes('{t("common.cancel")}'), "Cancel keeps its label while importing");
  assert.equal(cancelButton.includes("import.importingShort"), false, "importing copy must not replace Cancel");
  assert.ok(cancelButton.includes('disabled={busy === "confirm"}'), "Cancel is only disabled while the import runs");
  const confirmStart = importer.indexOf("onClick={() => void confirm()}");
  const confirmButton = importer.slice(importer.lastIndexOf("<button", confirmStart), importer.indexOf("</button>", confirmStart));
  assert.ok(confirmButton.includes('t("import.importingShort")') && confirmButton.includes('t("import.importButton"'));
  assert.ok(confirmButton.includes('aria-busy={busy === "confirm"}'));
});

test("SettingsPanel keeps a draft, resets on cancel, and calls config_save with settings", async () => {
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "config_get", "config_save", "settingsPatch(loaded, draft)", "{ settings: patch }", "common.cancel", "settings.reload",
    "setDraft({ ...loaded })", "setDraft({ ...stored })", "allow_relative_paths", "backup_keep", "log_keep",
    "readOnly", "parseKeepCountInput", "settings.configDirHintBefore", "disabled={busy}", "settings.language",
  ]) {
    assert.ok(settings.includes(fragment), `settings panel is missing ${fragment}`);
  }
});

test("UninstallPanel requires review then confirmation for both modes", async () => {
  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    "uninstall_preview", "uninstall_confirm", 'stage !== "reviewed"', "uninstall.confirmPurge",
    "uninstall.confirmUninstall", "uninstall.reviewPurge", "uninstall.reviewUninstall", "uninstallRiskSummary", "uninstallOutcomeText",
    "onUninstalled", "uninstall.kept", "uninstall.removed",
    "uninstallErrorMessage",
  ]) {
    assert.ok(uninstall.includes(fragment), `uninstall panel is missing ${fragment}`);
  }
  assert.equal(/resultItems|previewItems/.test(uninstall), false);
  for (const fragment of [
    "normalizeUninstallPreview", "uninstall.impactTitle", "uninstall.blockers", "uninstall.warnings",
    "uninstall.loaders", "uninstall.loader.line", "uninstall.purgeDeletions", "uninstall.retainedData",
    "uninstall.retainedBackups", "uninstall.retainedConfig", "uninstall.targetsNeverDeleted",
    "uninstall.blockedConfirm", "uninstallIssueText", "uninstallLoaderStateLabel", "uninstallRetainedDataFiles",
    "impact.canApply", "disabled={busy || !impact || !impact.canApply || (purge && !purgeAcknowledged)}",
    "uninstall.purgeCheck", "uninstall-purge-acknowledge", "purgeAcknowledged",
  ]) {
    assert.ok(uninstall.includes(fragment), `uninstall panel is missing ${fragment}`);
  }
});

test("GeneratedFilePanel offers shell selection, preview, reload command, and copy buttons", async () => {
  const generated = await source("GeneratedFilePanel");
  for (const fragment of ["generated_preview", "reload_command", "SHELLS", "copyToClipboard", "common.copy", "generated.previewTitle", "generated.reloadTitle"]) {
    assert.ok(generated.includes(fragment), `generated panel is missing ${fragment}`);
  }
});

test("Sync page focuses on generated files; Import/Export moved to dialogs and nav is grouped", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /page !== "sync"[^]*<PageHeader title=\{i18n\.t\("sync\.title"\)\} subtitle=\{i18n\.t\("sync\.subtitle"\)\} \/>[^]*<GeneratedFilePanel \/>/,
    "Sync focuses on generated files and reload commands");
  const syncStart = app.indexOf('page !== "sync"');
  const syncEnd = app.indexOf('page !== "doctor"', syncStart);
  const syncBody = app.slice(syncStart, syncEnd);
  assert.equal(syncBody.includes("ImportPanel"), false, "Import no longer lives inside the Sync page");
  assert.match(app, /importOpen && <ImportPanel onClose=\{\(\) => setImportOpen\(false\)\} onImported=\{invalidateAliasData\} \/>/,
    "the Aliases/Settings Import action opens the shared modal dialog");
  assert.match(app, /exportOpen && <ExportDialog onClose=\{\(\) => setExportOpen\(false\)\} \/>/,
    "Export opens from Data & backup as a dialog");
  assert.match(app, /NAV_GROUPS\.map/);
  assert.match(app, /nav\.groupWorkspace/);
  assert.match(app, /nav\.groupSystem/);
  assert.match(app, /hidden=\{page !== "aliases"\}/);
  assert.match(app, /refreshToken=\{dataVersion\}/);
  assert.match(app, /onUninstalled=\{invalidateAliasData\}/);
  assert.match(app, /statusShellText\(status, language\)/);
  assert.match(app, /t\("aliases\.clearFilters"\)/);
  assert.match(app, /onOpenImport=\{openImportDialog\}/);
  assert.match(app, /nextDataVersion/);
  assert.match(app, /doctorAlerts/);
  assert.equal(app.includes("StatusDrawer"), false, "the bottom status drawer is removed in favour of the sidebar popover");
});

test("external CLI writes become visible on page switches and focus without clobbering drafts", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const refreshStart = app.indexOf("const refreshSharedData = useCallback");
  assert.ok(refreshStart >= 0, "App must define a shared refresh helper");
  const refreshEnd = app.indexOf("// Focus, visibility and page switches", refreshStart);
  assert.ok(refreshEnd > refreshStart, "the shared token helper must end before the shell scheduler");
  const refresh = app.slice(refreshStart, refreshEnd);
  assert.ok(refresh.includes("setDataVersion((value) => nextDataVersion(value));"),
    "external refreshes bump the token read by Aliases and Doctor");
  assert.equal(refresh.includes("loadShellState"), false,
    "the cheap shared token refresh must not probe shell executables itself");

  // Shell startup probing is debounced/coalesced and sequence-guarded.
  const scheduleStart = app.indexOf("const scheduleShellStateRefresh = useCallback");
  assert.ok(scheduleStart >= 0, "App must define a debounced shell refresh scheduler");
  const scheduleEnd = app.indexOf("useEffect(() => () => {", scheduleStart);
  const scheduler = app.slice(scheduleStart, scheduleEnd);
  assert.ok(scheduler.includes("if (shellRefreshTimerRef.current !== null) return;"),
    "bursts of focus/visibility/page events coalesce into one probe");
  assert.ok(scheduler.includes("shellRefreshTimerRef.current = setTimeout(() => {"));
  assert.ok(scheduler.includes("void loadShellState();"));
  assert.ok(scheduler.includes("SHELL_STATE_REFRESH_DEBOUNCE_MS"));
  assert.ok(app.includes("clearTimeout(shellRefreshTimerRef.current);"),
    "pending debounced probes are cancelled on unmount");

  const invalidateStart = app.indexOf("const invalidateAliasData = () => {");
  assert.ok(invalidateStart >= 0);
  const invalidate = app.slice(invalidateStart, app.indexOf("};", invalidateStart));
  assert.ok(invalidate.includes("refreshSharedData();"), "import/uninstall bump the shared token");
  assert.ok(invalidate.includes("scheduleShellStateRefresh();"),
    "uninstall/import completions re-read shell startup state via the scheduler");

  const loadStart = app.indexOf("const loadShellState = useCallback");
  assert.ok(loadStart >= 0);
  const loadEnd = app.indexOf("const refreshSharedData", loadStart);
  const loader = app.slice(loadStart, loadEnd);
  for (const fragment of [
    "const shellStateRequestRef = useRef(0);",
    "const request = ++shellStateRequestRef.current;",
    "if (request !== shellStateRequestRef.current) return null;",
    "if (request === shellStateRequestRef.current) setShellStateLoading(false);",
  ]) {
    assert.ok(fragment === "const shellStateRequestRef = useRef(0);" ? app.includes(fragment) : loader.includes(fragment),
      `loadShellState sequence guard is missing ${fragment}`);
  }
  assert.ok((loader.match(/request !== shellStateRequestRef\.current/g) ?? []).length >= 2,
    "both success and error paths ignore stale responses");
  assert.ok(app.includes("initialFirstRunPendingRef"),
    "the first-run wizard is opened once by the first observed shell state");
  const firstRunStart = app.indexOf("initialFirstRunPendingRef");
  const firstRunEffectStart = app.indexOf("useEffect(() => {", firstRunStart);
  const firstRunEffectEnd = app.indexOf("}, [shellState]);", firstRunEffectStart);
  assert.ok(firstRunEffectStart > 0 && firstRunEffectEnd > firstRunEffectStart);
  const firstRunEffect = app.slice(firstRunEffectStart, firstRunEffectEnd);
  const pendingGuard = firstRunEffect.indexOf("if (!initialFirstRunPendingRef.current || !shellState) return;");
  const pendingClear = firstRunEffect.indexOf("initialFirstRunPendingRef.current = false;");
  const wizardOpen = firstRunEffect.indexOf("if (shellState.firstRun) setShowShellWizard(true);");
  assert.ok(pendingGuard >= 0 && pendingGuard < pendingClear && pendingClear < wizardOpen,
    "the first non-null state (including recovery after a failed initial read) may open the wizard exactly once");
  assert.ok(app.includes("background refresh that recovers after the initial read failed"),
    "the auto-recovery behavior is documented next to the once-only guard");
  assert.equal(app.includes("open the wizard only on this explicit Retry path"), false,
    "the stale comment claiming only Retry can open the wizard is gone");
  assert.ok(app.includes("Explicit Retry may reopen the first-run wizard"),
    "Retry keeps its explicit reopen-and-focus behavior for first-run state");

  // Window focus and visibility handlers each refresh config, shared data and
  // schedule the shell probe (asserted separately so focus cannot piggyback on
  // the visibility branch).
  const onFocusStart = app.indexOf("const onFocus = () => {");
  const onVisibilityStart = app.indexOf("const onVisibilityChange = () => {", onFocusStart);
  assert.ok(onFocusStart >= 0 && onVisibilityStart > onFocusStart);
  const onFocusBody = app.slice(onFocusStart, onVisibilityStart);
  assert.ok(onFocusBody.includes("void refreshSharedConfig();"), "focus re-reads shared config");
  assert.ok(onFocusBody.indexOf("void refreshSharedConfig();") < onFocusBody.indexOf("refreshSharedData();"),
    "focus keeps the dirty-safe config refresh and adds shared data refresh");
  assert.ok(onFocusBody.includes("scheduleShellStateRefresh();"),
    "focus schedules the debounced shell state probe");
  const visibilityEnd = app.indexOf('window.addEventListener("focus", onFocus)', onVisibilityStart);
  const visibilityBody = app.slice(onVisibilityStart, visibilityEnd);
  const visibleGuard = visibilityBody.indexOf('if (document.visibilityState === "visible") {');
  assert.ok(visibleGuard >= 0, "visibility refreshes only when the document becomes visible");
  const guarded = visibilityBody.slice(visibleGuard);
  assert.ok(guarded.includes("void refreshSharedConfig();"));
  assert.ok(guarded.indexOf("void refreshSharedConfig();") < guarded.indexOf("refreshSharedData();"));
  assert.ok(guarded.includes("scheduleShellStateRefresh();"));

  // Sidebar navigation bumps the shared token only when the page changes and
  // schedules one coalesced shell state probe.
  const navStart = app.indexOf("const navigate = (id: Page) => {");
  const navBody = app.slice(navStart, app.indexOf("};", navStart));
  assert.ok(navBody.includes("refreshSharedData();") && navBody.includes("scheduleShellStateRefresh();"),
    "every navigation click re-reads shared data, including the current page (F2-15)");
  assert.equal(navBody.includes("if (id !== page) { refreshSharedData()"), false,
    "F2-15: same-page navigation also refreshes; the old conditional refresh is gone");

  // Aliases, Doctor and shell state all receive the shared refresh token.
  assert.ok(app.includes("externalRefreshToken={dataVersion}"));
  assert.ok(app.includes('<DoctorPanel active={page === "doctor"} refreshToken={dataVersion} onSharedDataChanged={refreshShellState} />'),
    "Doctor refreshes when visible/on focus and refreshes shell banner state after actions");
  assert.ok(app.includes("shellStatuses={shellState?.shells ?? EMPTY_SHELL_STATUSES}"));

  // Unsaved wizard drafts stay in local state: the list reload effect never
  // closes or rewrites the open wizard, and save still merges the stored
  // revision for optimistic conflict detection.
  const aliases = app.slice(app.indexOf("export function AliasesPage"), app.indexOf("export function PlaceholderPage"));
  const reloadStart = aliases.indexOf("const load = async () => {");
  const reloadEnd = aliases.indexOf("}, [query, fuzzy, selectedTags, reloadToken, refreshToken]);", reloadStart);
  assert.ok(reloadStart >= 0 && reloadEnd > reloadStart);
  const reloadEffect = aliases.slice(aliases.lastIndexOf("useEffect(() => {", reloadStart), reloadEnd);
  assert.equal(reloadEffect.includes("setWizard"), false,
    "reloading the list must keep an open editor draft intact");
  assert.ok(aliases.includes("mergeEditedAlias(wizard.alias, draft)"),
    "saving an edited draft must still use the stored revision for conflict rejection");

  // A background refresh clears the stale local save/sync banner, while the
  // local reload token after a save does not.
  const bannerRefreshStart = aliases.indexOf("const lastExternalRefresh = useRef(externalRefreshToken);");
  assert.ok(bannerRefreshStart >= 0);
  const bannerRefreshEnd = aliases.indexOf("}, [externalRefreshToken, language]);", bannerRefreshStart);
  assert.ok(bannerRefreshEnd > bannerRefreshStart);
  const bannerRefresh = aliases.slice(bannerRefreshStart, bannerRefreshEnd);
  assert.ok(bannerRefresh.includes("if (lastExternalRefresh.current === externalRefreshToken) return;"));
  assert.ok(bannerRefresh.includes("retainAutoSyncNoticeOnExternalRefresh(previous, language)"));
  assert.equal(bannerRefresh.includes("setSyncAutoSync(null)"), false,
    "external refreshes must not drop warning-level auto-sync notices");
  assert.equal(bannerRefresh.includes("reloadToken"), false,
    "the save confirmation must survive the local post-save refresh");

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "export function DoctorPanel({",
    "active?: boolean;",
    "refreshToken?: number;",
    "onSharedDataChanged?: () => void;",
    "if (!active) return;",
    "onSharedDataChanged?.();",
    "const announce = announceNextScan.current;",
    "announceNextScan.current = false;",
    "if (announce && findingCount !== null) {",
    "}, [reloadToken, refreshToken, active]);",
    "announceNextScan.current = true;",
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel refresh wiring is missing ${fragment}`);
  }
  assert.equal(doctor.includes("reloadToken > 0 && findingCount"), false,
    "background refreshes must not replay a previous Rescan announcement");
  const doctorEffectStart = doctor.indexOf("if (!active) return;");
  const doctorEffect = doctor.slice(doctorEffectStart, doctor.indexOf("}, [reloadToken, refreshToken, active]);", doctorEffectStart));
  assert.ok(doctorEffect.indexOf('tauriInvoke("doctor_status")') >= 0
    && doctorEffect.indexOf('tauriInvoke("scan_overrides")') >= 0);
  const runActionStart = doctor.indexOf("const runAction = useCallback");
  const runAction = doctor.slice(runActionStart, doctor.indexOf("const counts = severityCounts", runActionStart));
  const installCall = runAction.indexOf('tauriInvoke("shell_install"');
  const syncCall = runAction.indexOf('tauriInvoke("sync_aliases"');
  const refreshCall = runAction.indexOf("onSharedDataChanged?.();");
  const rescanCall = runAction.indexOf("setReloadToken((value) => value + 1)");
  assert.ok(installCall > 0 && syncCall > 0 && refreshCall > Math.max(installCall, syncCall) && refreshCall < rescanCall,
    "Doctor actions must refresh shared shell state after the backend action and before rescanning");
  const cancelledGuard = doctorEffect.indexOf("if (cancelled) return;");
  const announceRead = doctorEffect.indexOf("const announce = announceNextScan.current;");
  const announceReset = doctorEffect.indexOf("announceNextScan.current = false;");
  assert.ok(cancelledGuard >= 0 && announceRead > cancelledGuard && announceReset > announceRead,
    "a cancelled scan must leave the announcement intent for the replacement scan");
  assert.ok(doctorEffect.indexOf("],).then") >= 0 || doctorEffect.includes("]).then"),
    "the announcement must be consumed inside the settled-scan callback");
});

test("generated file preview masks sensitive environment values before rendering and copying", async () => {
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  const start = commands.indexOf("pub fn generated_preview(");
  assert.ok(start >= 0, "generated_preview command is missing");
  const end = commands.indexOf("pub fn reload_command(", start);
  assert.ok(end > start, "generated_preview must end before reload_command");
  const body = commands.slice(start, end);
  assert.ok(body.includes("mask_generated_environment("),
    "generated_preview must pass the file content through the sensitive-env masker");
  assert.ok(body.includes("&content, &kind"),
    "the masker must apply the shell-specific assignment syntax");
  assert.ok(body.includes("Ok(aliasmgr_core::shells::common::mask_generated_environment("),
    "the preview must return the masked content rather than raw file bytes");
  const generated = await source("GeneratedFilePanel");
  assert.ok(generated.includes('<pre className="code-block">{preview}</pre>'),
    "the preview panel renders the already-masked backend response");
  assert.ok(generated.includes("copy(preview,"), "Copy copies the masked preview, not the file");
});

test("purge completion refresh uses only existence-guarded read commands", async () => {
  const uninstall = await source("UninstallPanel");
  const confirmStart = uninstall.indexOf("const confirm = async");
  const confirmBody = uninstall.slice(confirmStart, uninstall.indexOf("const retainedData", confirmStart));
  assert.ok(
    confirmBody.indexOf('tauriInvoke("uninstall_confirm", { purge })') < confirmBody.indexOf("onUninstalled?.()"),
    "uninstall completion notifies App after the confirmed cleanup",
  );
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /onUninstalled=\{invalidateAliasData\}/);
  const invalidateStart = app.indexOf("const invalidateAliasData = () => {");
  const invalidateBody = app.slice(invalidateStart, app.indexOf("};", invalidateStart));
  assert.ok(invalidateBody.includes("refreshSharedData();") && invalidateBody.includes("scheduleShellStateRefresh();"));
  const refreshStart = app.indexOf("const refreshSharedData = useCallback");
  const refreshBody = app.slice(refreshStart, app.indexOf("const scheduleShellStateRefresh", refreshStart));
  assert.ok(refreshBody.includes("setDataVersion((value) => nextDataVersion(value));"));
  for (const write of ["create_alias", "update_alias", "set_alias_enabled", "delete_alias", "import_confirm", "sync_aliases", "uninstall_confirm"]) {
    assert.equal(invalidateBody.includes(write) || refreshBody.includes(write), false,
      `post-uninstall refresh must not invoke ${write}`);
  }
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  for (const fragment of [
    "fn existing_database() -> Result<Option<Database>, String>",
    "Database::open_existing(path)",
    "pub fn list_aliases() -> Result<Vec<AliasDto>, String>",
    "pub fn search_aliases(request: SearchRequest) -> Result<Vec<AliasDto>, String>",
    "pub fn tag_counts() -> Result<BTreeMap<String, usize>, String>",
    "pub fn overridden_definitions() -> Result<Vec<serde_json::Value>, String>",
    "Database::open_in_memory().map_err(|error| error.to_string())?",
  ]) {
    assert.ok(commands.includes(fragment), `missing missing-db guard: ${fragment}`);
  }
  const listStart = commands.indexOf("pub fn list_aliases()");
  assert.ok(commands.slice(listStart, listStart + 260).includes("let Some(database) = existing_database()? else"));
  const searchStart = commands.indexOf("pub fn search_aliases(");
  assert.ok(commands.slice(searchStart, searchStart + 320).includes("let Some(database) = existing_database()? else"));
  const tagStart = commands.indexOf("pub fn tag_counts()");
  assert.ok(commands.slice(tagStart, tagStart + 240).includes("let Some(database) = existing_database()? else"));
});

test("TagInput has a real label, id, and accessible remove controls", async () => {
  const tagInput = await source("TagInput");
  for (const fragment of ['htmlFor={inputId}', 'id={inputId}', "aria-label", "useId", 't("common.remove")', "datalist"]) {
    assert.ok(tagInput.includes(fragment), `tag input is missing ${fragment}`);
  }
});

test("localized errors survive language changes through LocalizedMessage", async () => {
  for (const [name, fragments] of [
    ["ShellSettingsPanel", [
      "const [error, setError] = useState<LocalizedMessage | null>(null);",
      "const [notice, setNotice] = useState<LocalizedMessage | null>(null);",
      "const [loaderError, setLoaderError] = useState<LocalizedMessage | null>(null);",
      "{notice.render(language, t)}",
      "{error.render(language, t)}",
      "error={loaderError ? loaderError.render(language, t) : null}",
    ]],
    ["ShellSetupWizard", [
      "const [actionError, setActionError] = useState<LocalizedMessage | null>(null);",
      "{actionError.render(language, t)}",
    ]],
    ["ShellStartupBanner", [
      "const [error, setError] = useState<LocalizedMessage | null>(null);",
      "{error.render(language, t)}",
    ]],
    ["UninstallPanel", [
      "const [error, setError] = useState<LocalizedMessage | null>(null);",
      "{error.render(language, t)}",
    ]],
    ["DoctorPanel", [
      "const [actionError, setActionError] = useState<LocalizedMessage | null>(null);",
      "const [actionNotice, setActionNotice] = useState<LocalizedMessage | null>(null);",
      "const [copyNotice, setCopyNotice] = useState<LocalizedMessage | null>(null);",
      "const [copyError, setCopyError] = useState<LocalizedMessage | null>(null);",
      "{actionNotice.render(language, t)}",
      "{actionError.render(language, t)}",
      "{copyError.render(language, t)}",
      "{copyNotice.render(language, t)}",
    ]],
    ["GeneratedFilePanel", [
      "const [error, setError] = useState<LocalizedMessage | null>(null);",
      "const [syncMessage, setSyncMessage] = useState<LocalizedMessage | null>(null);",
      "const [syncError, setSyncError] = useState<LocalizedMessage | null>(null);",
      "{syncMessage.render(language, t)}",
      "{syncError.render(language, t)}",
      "{error.render(language, t)}",
    ]],
    ["ImportPanel", [
      "const [error, setError] = useState<LocalizedMessage | null>(null);",
      "{error.render(language, t)}",
    ]],
  ] as const) {
    const component = await source(name);
    for (const fragment of fragments) {
      assert.ok(component.includes(fragment), `${name} is missing ${fragment}`);
    }
  }
  // Language effects only clear hidden announcements; message state survives.
  const panel = await source("ShellSettingsPanel");
  const panelLangEnd = panel.indexOf("}, [language]);");
  const panelLang = panel.slice(panel.lastIndexOf("useEffect", panelLangEnd), panelLangEnd);
  assert.ok(panelLang.includes("setPreviewAnnouncement(null);") && panelLang.includes("setResultAnnouncement(null);"));
  assert.equal(panelLang.includes("setError(null);") || panelLang.includes("setNotice(null);") || panelLang.includes("setLoaderError(null);"), false,
    "ShellSettingsPanel must keep notices/errors to re-render them");
  const wizard = await source("ShellSetupWizard");
  const wizardLangEnd = wizard.indexOf("}, [language]);");
  const wizardLang = wizard.slice(wizard.lastIndexOf("useEffect", wizardLangEnd), wizardLangEnd);
  assert.equal(wizardLang.includes("setActionError(null);"), false, "wizard action errors are preserved");
  const banner = await source("ShellStartupBanner");
  assert.equal(banner.includes("useEffect(() => { setError(null); }, [language]);"), false,
    "banner errors are preserved across language changes");
  const uninstall = await source("UninstallPanel");
  assert.equal(uninstall.includes("useEffect(() => { setError(null); }, [language]);"), false,
    "uninstall errors are preserved across language changes");
  const generated = await source("GeneratedFilePanel");
  const generatedLangEnd = generated.indexOf("}, [language]);");
  const generatedLang = generated.slice(generated.lastIndexOf("useEffect", generatedLangEnd), generatedLangEnd);
  assert.ok(generatedLang.includes("setPreviewAnnouncement(null);"));
  assert.equal(generatedLang.includes("setError(null);") || generatedLang.includes("setSyncMessage(null);") || generatedLang.includes("setSyncError(null);"), false,
    "generated panel errors/messages are preserved");
  const importPanel = await source("ImportPanel");
  assert.equal(importPanel.includes("[language]"), false, "ImportPanel keeps its error to re-render; no clear effect is needed");
});

test("accessibility styles provide focus-visible, horizontal table scroll, and responsive layout", async () => {
  const css = await readFile(new URL("./styles.css", import.meta.url), "utf8");
  assert.ok(css.includes(":focus-visible"));
  assert.ok(css.includes("overflow: visible"));
  assert.ok(css.includes("min-width: 760px"));
  assert.ok(css.includes("table-layout: fixed"));
  assert.ok(css.includes("@media (max-width: 900px)"));
  assert.equal(css.includes("min-width: 940px"), false, "the 940px floor must not reintroduce default-window overflow");
  assert.equal(css.includes("@media (max-width: 760px)"), false, "the 760px breakpoint is below the 860px minimum window");
  assert.equal(css.includes("@media (max-width: 940px)"), false, "the compact breakpoint must cover the 660px table plus sidebar");
  assert.ok(css.includes("visually-hidden"));
});

test("restriction helpers trim paths, validate absolute paths, and survive edits", () => {
  assert.equal(normalizeRestriction(null), null);
  assert.deepEqual(
    normalizeRestriction({ mode: "whitelist", paths: [" /srv/a ", "", " /srv/a ", "/srv/b"] }),
    { mode: "whitelist", paths: ["/srv/a", "/srv/b"] },
  );
  assert.deepEqual(
    finalizeAliasDraft({
      ...baseAlias(),
      restriction: { mode: "blacklist", paths: [" /srv/cache "] },
    }).restriction,
    { mode: "blacklist", paths: ["/srv/cache"] },
  );

  assert.equal(isAbsolutePath("/srv/a", "posix"), true);
  assert.equal(isAbsolutePath("C:\\work", "windows"), true);
  assert.equal(isAbsolutePath("C:/work", "windows"), true);
  assert.equal(isAbsolutePath("\\\\server\\share", "windows"), true);
  assert.equal(isAbsolutePath("relative/path", "posix"), false);
  assert.equal(isAbsolutePath("/srv/a", "windows"), false);
  assert.equal(isAbsolutePath("C:\\work", "posix"), false);
  assert.equal(restrictionModeLabel("whitelist", "en"), "whitelist");
  assert.equal(restrictionModeLabel("blacklist", "zh"), "黑名单");
  assert.equal(restrictionModeLabel("custom", "en"), "custom");

  const restrictedDraft = {
    ...baseAlias(),
    restriction: { mode: "whitelist" as const, paths: ["/srv/a"] },
  };
  assert.deepEqual(foldRestrictionPath(restrictedDraft, " /srv/b ").restriction, {
    mode: "whitelist",
    paths: ["/srv/a", "/srv/b"],
  });
  assert.deepEqual(foldRestrictionPath(restrictedDraft, " /srv/a ").restriction, {
    mode: "whitelist",
    paths: ["/srv/a"],
  });
  assert.deepEqual(foldRestrictionPath(restrictedDraft, "   ").restriction, {
    mode: "whitelist",
    paths: ["/srv/a"],
  });
  assert.equal(
    foldRestrictionPath({ ...baseAlias(), restriction: null }, "/srv/b").restriction,
    null,
  );

  const original = baseAlias();
  const edited = {
    ...original,
    restriction: { mode: "blacklist" as const, paths: [" /srv/a "] },
  };
  assert.deepEqual(mergeEditedAlias(original, edited).restriction, {
    mode: "blacklist",
    paths: ["/srv/a"],
  });

  const missingPaths = {
    ...baseAlias(),
    restriction: { mode: "whitelist" as const, paths: [] },
  };
  assert.deepEqual(validateAliasDraft(missingPaths, "en", { platform: "windows" }), [
    "Add at least one absolute directory for the execution restriction.",
  ]);
  const relative = {
    ...baseAlias(),
    restriction: { mode: "whitelist" as const, paths: ["relative"] },
  };
  assert.deepEqual(validateAliasDraft(relative, "en", { platform: "windows" }), [
    "Every restriction directory must be an absolute path.",
  ]);
  assert.deepEqual(validateAliasDraft({ ...baseAlias(), restriction: null }, "en", { platform: "windows" }), []);
});

// ── sync / doctor action / explanations ───────────────────────────

function doctorFinding(code: string, shell: string | null = "bash") {
  return { shell, severity: "warning", code, message: "", action: null, detail: null };
}

test("doctor finding codes map to exactly one actionable button", () => {
  for (const code of ["generated_missing", "stale", "sync_failed", "generated_unreadable", "generated_modified", "render_failed"]) {
    assert.equal(doctorActionFor(doctorFinding(code)), "sync", code);
  }
  assert.equal(doctorActionFor(doctorFinding("loader_missing", "powershell7")), "install_loader");
  assert.equal(doctorActionFor(doctorFinding("loader_missing", null)), null, "install needs a shell");
  assert.equal(doctorActionFor(doctorFinding("loader_unsupported", "powershell5")), null,
    "an unavailable shell must not offer an install button that always fails");
  assert.equal(doctorActionFor(doctorFinding("database_missing", null)), null);
  assert.equal(doctorActionFor(doctorFinding("unreliable_filesystem", null)), null);
  assert.equal(doctorActionFor(doctorFinding("loader_unreadable", "bash")), null);
  assert.equal(doctorActionFor(doctorFinding("loader_shared_path", null)), null);
  assert.equal(doctorActionFor(doctorFinding("config_invalid", null)), null);
  assert.equal(doctorActionFor(doctorFinding("unknown_code")), null);

  assert.equal(doctorActionLabel("sync", "en"), "Sync now");
  assert.equal(doctorActionLabel("sync", "zh"), "立即同步");
  assert.equal(doctorActionLabel("install_loader", "en"), "Install shell integration");
  assert.equal(doctorActionLabel("install_loader", "zh"), "安装 Shell 集成");
});

test("doctor and sync commands use explicit invocation payloads", () => {
  assert.deepEqual(syncAliasesArgs(), {});
  assert.deepEqual(shellInstallArgs("powershell7"), { shell: "powershell7" });
  assert.deepEqual(shellInstallArgs("bash"), { shell: "bash" });
});

test("sync responses are normalized defensively", () => {
  assert.deepEqual(normalizeSyncRun(null), { revision: 0, failed: false, results: [] });
  const run = normalizeSyncRun({
    revision: 7,
    failed: false,
    results: [
      {
        shell: "powershell7",
        status: "failed",
        error: "boom",
        error_code: "sync_permission",
        generated_path: "C:\\cfg\\generated\\powershell7.ps1",
        reload_command: ". 'C:\\cfg\\generated\\powershell7.ps1'",
        loader_installed: false,
        loader_error_code: "loader_unsafe",
      },
      { shell: "bash", status: "ok" },
    ],
  });
  assert.equal(run.revision, 7);
  assert.equal(run.failed, true, "a failed result implies a failed run");
  assert.equal(run.results.length, 2);
  assert.equal(run.results[0].error, "boom");
  assert.equal(run.results[0].error_code, "sync_permission");
  assert.equal(run.results[0].loader_installed, false);
  assert.equal(run.results[0].loader_error_code, "loader_unsafe");
  assert.equal(run.results[1].generated_path, "");
  assert.equal(run.results[1].error_code, null);
  assert.equal(run.results[1].loader_installed, false);
  assert.equal(run.results[1].loader_error_code, null);
});

test("generated preview errors become localized, actionable copy", () => {
  assert.equal(
    generatedPreviewErrorMessage("generated_missing:bash", "en"),
    "No generated file for Bash yet. Run Sync to create it.",
  );
  assert.match(
    generatedPreviewErrorMessage("generated_permission:powershell7", "en"),
    /access was denied/,
  );
  assert.match(
    generatedPreviewErrorMessage("generated_unreadable:zsh", "en"),
    /not valid UTF-8/,
  );
  assert.match(
    generatedPreviewErrorMessage("generated_unsupported_shell", "en"),
    /does not support/,
  );
  assert.match(
    generatedPreviewErrorMessage("generated_read_error:bash", "en"),
    /could not be read/,
  );
  assert.match(
    generatedPreviewErrorMessage("generated_missing:bash", "zh"),
    /还没有生成文件/,
  );
  assert.equal(
    generatedPreviewErrorMessage("some other failure", "en"),
    "some other failure",
    "unknown errors stay visible instead of disappearing",
  );
});

test("sync and loader failure codes become localized, non-raw messages", () => {
  assert.match(syncErrorMessage("sync_permission", "en"), /access was denied/);
  assert.match(syncErrorMessage("sync_missing", "en"), /required for sync is missing/);
  assert.match(syncErrorMessage("sync_locked", "en"), /Another sync is already running/);
  assert.match(syncErrorMessage("sync_database", "zh"), /数据库/);
  assert.match(syncErrorMessage("totally-unknown", "en"), /Sync failed/);
  assert.doesNotMatch(syncErrorMessage("sync_io", "en"), /os error/);

  assert.match(syncFailureMessage("sync_permission", "en"), /access was denied/);
  assert.match(syncFailureMessage("sync_failed", "en"), /syntax check/);
  assert.match(syncFailureMessage(null, "zh"), /同步失败/);

  assert.match(loaderErrorMessage("loader_permission", "en"), /access was denied/);
  assert.match(loaderErrorMessage("loader_unsafe", "en"), /unpaired Alias Manager markers/);
  assert.doesNotMatch(loaderErrorMessage("loader_unsafe", "en"), /before installing/);
  assert.match(loaderErrorMessage("loader_unreadable", "en"), /not valid UTF-8/);
  assert.match(loaderErrorMessage("loader_unreadable", "zh"), /UTF-8/);
  assert.match(loaderErrorMessage("loader_unsupported", "en"), /no loadable profile/);
  assert.match(loaderErrorMessage("loader_shared_path", "en"), /share this profile path/);
  assert.match(loaderErrorMessage("loader_io", "zh"), /无法读取或写入/);
  assert.doesNotMatch(loaderErrorMessage("loader_io", "en"), /os error/);
  assert.match(loaderErrorMessage("loader_failed", "en"), /Unable to update shell integration/);
  assert.match(uninstallErrorMessage("loader_unreadable", "en"), /not valid UTF-8/);
  assert.match(uninstallErrorMessage("loader_unreadable", "zh"), /UTF-8/);
  assert.match(uninstallErrorMessage("loader_unsafe", "en"), /unpaired Alias Manager markers/);
  assert.doesNotMatch(uninstallErrorMessage("loader_unsafe", "en"), /before installing/);
  assert.match(uninstallErrorMessage("loader_unsafe", "zh"), /标记不成对/);
  assert.match(uninstallErrorMessage("loader_shared_path", "en"), /share this profile path/);
  assert.equal(
    uninstallErrorMessage("database is locked", "en"),
    "database is locked",
    "non-loader failures stay visible",
  );
});

test("reload copy explains dot-sourcing, when to reload, and that the database is untouched", () => {
  assert.match(reloadCommandLabel("powershell7", "en"), /Dot-source command/);
  assert.match(reloadCommandLabel("powershell7", "zh"), /点源命令/);
  assert.match(reloadCommandLabel("bash", "en"), /Source command/);
  assert.match(reloadCommandLabel("zsh", "zh"), /source 命令/);

  const powershell = reloadCommandExplanation("powershell7", "en");
  assert.match(powershell, /leading `.`/);
  assert.match(powershell, /dot-source operator/);
  assert.match(powershell, /not a comma/);
  assert.match(powershell, /does not modify the database/);
  assert.match(powershell, /New shells/);

  const posix = reloadCommandExplanation("bash", "en");
  assert.match(posix, /`source`/);
  assert.match(posix, /current shell session/);

  const powershellZh = reloadCommandExplanation("powershell7", "zh");
  assert.match(powershellZh, /点源/);
  assert.match(powershellZh, /不会修改数据库/);
  assert.match(reloadHover("en"), /does not modify the database/);
  assert.match(reloadHover("zh"), /不会修改数据库/);
});

test("target type copy explains metadata semantics and warns without rewriting", () => {
  assert.match(targetTypeExplanation("en"), /classification and validation metadata/);
  assert.match(targetTypeExplanation("en"), /python test\.py/);
  assert.match(targetTypeExplanation("en"), /fixed argument/);
  assert.match(targetTypeExplanation("zh"), /分类和校验元数据/);
  assert.match(targetTypeExplanation("zh"), /固定参数/);

  const pythonDraft = {
    ...emptyAliasDraft(),
    target_type: "python_script",
    executable: "python test.py",
  };
  assert.match(targetExecutableWarning(pythonDraft, "en") ?? "", /fixed arguments/);
  assert.match(targetExecutableWarning(pythonDraft, "zh") ?? "", /固定参数/);

  const nativeDraft = {
    ...emptyAliasDraft(),
    target_type: "native_executable",
    executable: "python test.py",
  };
  const nativeWarning = targetExecutableWarning(nativeDraft, "en") ?? "";
  assert.match(nativeWarning, /one program name/);
  assert.match(nativeWarning, /python/);
  assert.match(nativeWarning, /test\.py/);
  // The warning is advisory: the draft itself is untouched.
  assert.equal(nativeDraft.executable, "python test.py");

  assert.equal(
    targetExecutableWarning({ ...nativeDraft, executable: "C:\\Program Files\\tool.exe" }, "en"),
    null,
    "a real path with spaces is not a suspicious command line",
  );
  // A path followed by flags is still a single argv[0] to the executor.
  assert.notEqual(
    targetExecutableWarning(
      { ...nativeDraft, executable: "C:\\Program Files\\Tool\\tool.exe --flag" },
      "en",
    ),
    null,
    "path plus flag tail must warn",
  );
  assert.notEqual(
    targetExecutableWarning({ ...nativeDraft, executable: "/usr/bin/python test.py" }, "en"),
    null,
    "interpreter path plus script must warn",
  );
  assert.notEqual(
    targetExecutableWarning({ ...nativeDraft, executable: "python /srv/app/run.py" }, "en"),
    null,
    "a bare program plus a path argument must warn",
  );
  assert.notEqual(
    targetExecutableWarning({ ...nativeDraft, executable: "tool.exe C:\\input.txt" }, "en"),
    null,
    "a bare program plus a file argument must warn",
  );
  assert.notEqual(
    targetExecutableWarning(
      { ...nativeDraft, target_type: "python_script", executable: "bash /path/deploy.sh" },
      "en",
    ),
    null,
    "a bare interpreter plus a script path must warn for script types too",
  );
  assert.equal(
    targetExecutableWarning(
      {
        ...nativeDraft,
        target_type: "python_script",
        executable: "C:\\Program Files\\Python311\\python.exe",
      },
      "en",
    ),
    null,
    "a script-type path with spaces is not a command line",
  );
  assert.equal(
    targetExecutableWarning({ ...nativeDraft, executable: "C:\\Tools\\My Tool.exe" }, "en"),
    null,
    "a real path with a space in the directory name is not a command line",
  );
  assert.equal(
    targetExecutableWarning({ ...nativeDraft, executable: "C:\\Foo.exe Folder\\tool.exe" }, "en"),
    null,
    "an extension-like directory segment must not be mistaken for an argument tail",
  );
  assert.equal(
    targetExecutableWarning({ ...nativeDraft, executable: "C:\\Tools\\python venv\\python.exe" }, "en"),
    null,
    "an interpreter-like directory segment must not trigger the interpreter rule",
  );
  assert.notEqual(
    targetExecutableWarning(
      { ...nativeDraft, executable: "C:\\Program Files\\Tool\\tool.exe restart" },
      "en",
    ),
    null,
    "a token after an executable path is an argument tail",
  );
  assert.notEqual(
    targetExecutableWarning({ ...nativeDraft, executable: "  python test.py  " }, "en"),
    null,
    "surrounding whitespace must not hide a command line",
  );
  assert.equal(
    targetExecutableWarning(
      { ...nativeDraft, target_type: "change_directory", executable: "/tmp/my projects" },
      "en",
    ),
    null,
    "change_directory targets are paths, not command lines",
  );
  assert.equal(
    targetExecutableWarning({ ...nativeDraft, target_type: "batch", executable: "tool.bat arg" }, "en"),
    null,
  );
  assert.equal(
    targetExecutableWarning({ ...nativeDraft, executable: "git" }, "en"),
    null,
  );

  // Literal argv preview follows the core expansion rules.
  const previewDraft = {
    ...emptyAliasDraft(),
    executable: "python",
    fixed_args: ["test.py", "{{args}}"],
    pass_args: true,
  };
  assert.deepEqual(aliasArgvPreview(previewDraft, "<args>"), ["python", "test.py", "<args>"]);
  assert.deepEqual(
    aliasArgvPreview({ ...previewDraft, fixed_args: ["{{{{args}}}}"], pass_args: true }, "<args>"),
    ["python", "{{args}}", "<args>"],
  );
  assert.deepEqual(
    aliasArgvPreview({ ...previewDraft, fixed_args: ["test.py"], pass_args: false }, "<args>"),
    ["python", "test.py"],
  );
  assert.deepEqual(
    aliasArgvPreview(
      { ...previewDraft, executable: "C:\\Program Files\\Tool\\tool.exe --flag", fixed_args: [] },
      "<args>",
    ),
    ["C:\\Program Files\\Tool\\tool.exe --flag", "<args>"],
    "the whole executable string is one argv element",
  );
  // Blank fixed-argument rows are dropped by finalizeAliasDraft.
  assert.deepEqual(
    aliasArgvPreview({ ...previewDraft, fixed_args: ["test.py", "   ", ""] }, "<args>"),
    ["python", "test.py", "<args>"],
  );
  // An empty target does not pretend to be a program plus arguments.
  assert.deepEqual(
    aliasArgvPreview({ ...emptyAliasDraft(), executable: "", fixed_args: [] }, "<args>"),
    [],
  );
  // change_directory changes directory instead of executing the target.
  assert.deepEqual(
    aliasArgvPreview(
      {
        ...emptyAliasDraft(),
        target_type: "change_directory",
        executable: "/srv/project",
        working_directory: "/srv/other",
        fixed_args: ["ignored"],
      },
      "<args>",
    ),
    ["cd", "/srv/other"],
  );
});

test("config directory copy explains the fixed-at-startup rule and shows a platform example", () => {
  const windows = configDirExampleCommand("windows");
  assert.match(windows, /setx ALIASMGR_CONFIG_DIR/);
  assert.match(windows, /D:\\alias-manager/);
  const posix = configDirExampleCommand("posix");
  assert.match(posix, /export ALIASMGR_CONFIG_DIR=/);

  assert.match(configDirExplanation("en"), /fixed at startup/);
  assert.match(configDirExplanation("en"), /ALIASMGR_CONFIG_DIR=<path>/);
  assert.match(configDirExplanation("en"), /restart the app/);
  assert.match(configDirExplanation("zh"), /启动时固定/);
  assert.match(configDirExplanation("zh"), /重启应用/);
  assert.notEqual(
    configDirPlatformLabel("windows", "en"),
    configDirPlatformLabel("posix", "en"),
  );
});

test("sync and doctor panels expose actionable, disabled-while-busy controls", async () => {
  const generated = await source("GeneratedFilePanel");
  for (const fragment of [
    "sync_aliases",
    "syncAliasesArgs",
    "normalizeSyncRun",
    "generated.syncNow",
    "generated.syncComplete",
    "generated.syncFailed",
    "generated.syncNoShells",
    "generated.reloadRequired",
    "generated.loaderMissing",
    "generated.loaderError",
    "loaderErrorMessage",
    "generated.generatedPath",
    "generatedPreviewErrorMessage",
    "syncErrorMessage",
    "syncFailureMessage",
    "generated.errorDetails",
    "reloadCommandExplanation",
    "reloadCommandLabel",
    "reloadHover",
    "disabled={busy !== null}",
  ]) {
    assert.ok(generated.includes(fragment), `generated panel is missing ${fragment}`);
  }

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "doctorActionFor",
    "doctorActionLabel",
    "sync_aliases",
    "syncAliasesArgs",
    "shell_install",
    "shellInstallArgs",
    "doctor.purpose",
    "doctor.actionRunning",
    "doctor.syncResult",
    "doctor.syncFailedResult",
    "doctor.installResult",
    "doctor.installAlreadyPresent",
    "doctor.installIncomplete",
    "outcome?.installed !== true",
    "doctor.actionFailed",
    "loaderErrorMessage",
    "syncErrorMessage",
    "syncFailureMessage",
    "disabled={actionBusy !== null || loading}",
    "setReloadToken((value) => value + 1)",
  ]) {
    assert.ok(doctor.includes(fragment), `doctor panel is missing ${fragment}`);
  }
});

test("wizard and settings panels surface the new explanations", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "targetTypeExplanation",
    "targetExecutableWarning",
    "aliasArgvPreview",
    "argv-preview",
    "target-executable-warning",
  ]) {
    assert.ok(wizard.includes(fragment), `wizard is missing ${fragment}`);
  }

  const settings = await source("SettingsPanel");
  for (const fragment of [
    "configDirExampleCommand",
    "configDirExplanation",
    "copyExample",
    "settings.copyExample",
    "title={configDirExplanation(language)}",
  ]) {
    assert.ok(settings.includes(fragment), `settings is missing ${fragment}`);
  }
});

// ── GUI polish (tier A): CSS base, interaction feedback, a11y ─────

async function stylesText(): Promise<string> {
  return readFile(new URL("./styles.css", import.meta.url), "utf8");
}

function ruleBody(css: string, selector: string): string {
  const index = css.indexOf(`\n${selector}`);
  assert.ok(index >= 0, `styles.css is missing ${selector}`);
  const open = css.indexOf("{", index);
  const close = css.indexOf("}", open);
  assert.ok(open > index && close > open, `styles.css rule for ${selector} is malformed`);
  return css.slice(open + 1, close);
}

test("A1: one base button layer styles native controls everywhere", async () => {
  const css = await stylesText();
  const base = ruleBody(css, ":where(button) {");
  assert.match(base, /appearance:\s*none;/);
  assert.match(base, /cursor:\s*pointer;/);
  assert.match(base, /border-radius:\s*var\(--radius-sm\);/);
  assert.match(css, /--radius-sm:\s*6px;/);
  assert.equal(css.includes(".panel button, .alias-wizard button, .alias-table button"), false,
    "container-scoped button styling must not leave controls outside panels unstyled");
  assert.equal(css.includes(".panel button:hover"), false);
  // Shared variant layer: primary, secondary, ghost and danger all opt into a pointer cursor.
  assert.match(css, /\.btn-primary, \.btn-add-alias \{[^}]*cursor:\s*pointer;/);
  assert.match(css, /\.btn-secondary \{[^}]*cursor:\s*pointer;/);
  assert.match(css, /\.btn-ghost \{[^}]*cursor:\s*pointer;/);
  assert.match(css, /\.btn-danger \{[^}]*cursor:\s*pointer;/);
  // Active filter state is drawn with the single accent token.
  assert.match(ruleBody(css, ".tag-filter-trigger.is-active {"), /border-color:\s*var\(--accent-border\);/);
  assert.match(ruleBody(css, ".tag-filter-trigger.is-active {"), /background:\s*var\(--accent-soft\);/);
  assert.match(css, /--accent:\s*#3269d6;/);
});

test("A1: tag filters expose a labelled group and checkbox state", async () => {
  const facet = await source("TagFacet");
  for (const fragment of [
    'role="group"',
    'aria-label={t("aliases.tagFilters")}',
    'type="checkbox"',
    "checked={active}",
    "toggleTag(selected, tag)",
    "selected.includes(tag)",
  ]) {
    assert.ok(facet.includes(fragment), `TagFacet is missing ${fragment}`);
  }
  assert.equal(facet.includes("aria-pressed"), false, "aria-pressed is invalid on checkbox inputs");
});

test("A1: startup banner and retry actions use the shared button variants", async () => {
  const banner = await source("ShellStartupBanner");
  assert.ok(banner.includes('className="btn-primary btn-sm" onClick={onOpenSetup}'));
  assert.match(banner, /className="btn-primary btn-sm"\s+onClick=\{\(event\) => void reenableInvalid\(event\.currentTarget\)\}/);
  assert.match(banner, /className="btn-secondary btn-sm"\s+onClick=\{\(event\) => void ignoreInvalid\(event\.currentTarget\)\}/);
  assert.match(banner, /className="btn-secondary btn-sm"\s+onClick=\{\(event\) => void ignoreDetected\(event\.currentTarget\)\}/);
  assert.match(banner, /className="btn-secondary btn-sm"\s+onClick=\{acknowledge\}/);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /ref=\{startupRetryButtonRef\}[\s\S]*?className="btn-secondary btn-sm"[\s\S]*?aria-label=\{i18n\.t\("shellSetup\.retryAria"\)\}[\s\S]*?onClick=\{\(\) => void retryShellState\(\)\}/);
});

test("A2: every previously ghost class now has a CSS rule", async () => {
  const css = await stylesText();
  for (const selector of [
    ".tag-chip",
    ".hint.warning",
    ".sync-results",
    ".sync-result-list",
    ".sync-result",
    ".sync-result-ok",
    ".sync-result-failed",
    ".sync-result-header",
    ".sync-error-detail",
    ".reload-command-label",
    ".uninstall-impact",
    ".restriction-paths",
    ".shell-settings",
    ".alias-name-button",
    ".copy-feedback",
    ".discard-confirm",
  ]) {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    assert.match(css, new RegExp(`${escaped}\\s*[,{]`), `styles.css is missing a rule for ${selector}`);
  }
  assert.match(ruleBody(css, ".tag-chip, .tag-chip-list button {"), /border-radius:\s*var\(--radius-pill\);/);
  assert.match(css, /--radius-pill:\s*999px;/);
  const warning = ruleBody(css, ".hint.warning {");
  assert.match(warning, /color:\s*var\(--warning\);/);
  assert.match(css, /--warning:\s*#b45309;/);
  assert.notEqual(warning.match(/color:\s*var\((--[a-z-]+)\)/)?.[1], "--text-muted",
    "warning copy must not share the muted hint token");
});

test("A3: five-column aliases table keeps rows compact and fixed-layout", async () => {
  const css = await stylesText();
  const header = ruleBody(css, ".alias-table thead th {");
  assert.equal(/white-space:\s*nowrap/.test(header), false,
    "headers may wrap so long labels do not widen the table");
  assert.match(header, /position:\s*sticky;/);
  assert.equal(css.includes(".cell-target-type"), false,
    "the removed target-type column must not leave dead cell rules behind");
  assert.equal(css.includes(".col-details"), false, "the overlapping Details column is removed");
  const actions = ruleBody(css, ".alias-actions {");
  assert.match(actions, /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".status-text {"), /white-space:\s*nowrap;/);
  assert.match(ruleBody(css, ".tag-chip, .tag-chip-list button {"), /white-space:\s*nowrap;/);
  assert.match(css, /\.alias-table button, \.alias-actions button, \.btn-details \{ white-space: nowrap; \}/);
  assert.match(css, /--font-md:\s*14px;/);
  assert.match(css, /--space-1:\s*4px;/);
  assert.match(css, /--space-1-5:\s*6px;/);
  assert.match(ruleBody(css, ".alias-table {"), /table-layout:\s*fixed;/,
    "fixed layout gives every column a stable width in every language");
  assert.ok(css.includes(".alias-table { min-width: 760px; }"), "the table keeps a readable floor at the minimum window");
  assert.match(css, /\.alias-table \.col-description \{ width: auto; \}/);
  // Width budget: Name 28%, Tags 18%, Description flexible; Status 92px, Actions 88px.
  const widthPx = (selector: string, pattern: RegExp): number => {
    const body = ruleBody(css, selector);
    const match = body.match(pattern);
    assert.ok(match, `missing width in ${selector}`);
    return Number(match[1]);
  };
  const statusWidth = widthPx(".alias-table .col-status {", /width:\s*(\d+)px;/);
  const actionsWidth = widthPx(".alias-table .col-actions {", /width:\s*(\d+)px;/);
  const namePct = widthPx(".alias-table .col-name {", /width:\s*(\d+)%/);
  const tagsPct = widthPx(".alias-table .col-tags {", /width:\s*(\d+)%/);
  const spaceMatch = css.match(/--space-2:\s*(\d+)px;/);
  assert.ok(spaceMatch, "space-2 token must exist");
  const cellPadding = Number(spaceMatch[1]);
  assert.ok(ruleBody(css, ".alias-table th, .alias-table td {").includes("padding: var(--space-2) var(--space-2);"));
  // Name carries the alias name plus the command sub-line, so it is the widest fixed column.
  assert.ok(namePct > tagsPct);
  assert.ok(tagsPct > 0 && namePct + tagsPct < 60);
  assert.ok(statusWidth >= 80 && actionsWidth >= 72, "status switch and action buttons fit comfortably");
  const fixed = statusWidth + actionsWidth;
  const flexible = (namePct + tagsPct) / 100;
  const descriptionAt = (content: number): number => content - fixed - content * flexible;
  assert.ok(descriptionAt(760) >= 180, `minimum table description ${descriptionAt(760)}px`);
  assert.ok(descriptionAt(1100 - 240 - 64) >= 180, "default window keeps the description readable");
  assert.ok(descriptionAt(1400) >= 300, "wide window gives descriptions room to breathe");
  assert.ok(cellPadding > 0);
  assert.match(css, /\.alias-table \.cell-name, \.alias-table \.cell-target \{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap; \}/,
    "long names and targets truncate with a tooltip instead of wrapping letter by letter");
  assert.match(css, /\.alias-table \.cell-description \{ overflow-wrap: anywhere; \}/);
  assert.match(css, /\.cell-clamp \{[\s\S]*?-webkit-line-clamp: 2;/,
    "long descriptions are clamped to two lines");
  const table = await source("AliasTable");
  for (const fragment of ['className="tag-chip-list"', 'className="tag-chip"', 'className="cell-clamp"', "<colgroup>", "col-description", "title={alias.name}", "title={alias.executable}", "title={alias.description}"]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  for (const removed of ["cell-target-type", "cell-shells"]) {
    assert.equal(table.includes(removed), false, `AliasTable still renders the removed ${removed} cell`);
  }
  const i18nSource = await readFile(new URL("./i18n.ts", import.meta.url), "utf8");
  assert.equal(i18nSource.includes('"table.targetType"'), false, "dead target-type header key must be removed");
  assert.equal(i18nSource.includes('"table.shells"'), false, "dead shells header key must be removed");
});

test("A4: focus rings, sidebar state and disabled controls meet contrast", async () => {
  const css = await stylesText();
  assert.match(css, /--focus-ring-on-dark:\s*#8ab4ff;/);
  // The light sidebar uses the global accent focus ring; active state keeps a left accent bar.
  assert.match(css, /:where\(button, input, select, textarea, summary, a, \[tabindex\]\):focus-visible \{/);
  const active = ruleBody(css, ".sidebar-nav-item.active {");
  assert.match(active, /inset 3px 0 0/);
  assert.match(active, /background:\s*var\(--surface-sidebar-active\);/);
  const sidebarActive = css.match(/--surface-sidebar-active:\s*(#[0-9a-f]+);/)?.[1];
  const sidebarHover = css.match(/--surface-sidebar-hover:\s*(#[0-9a-f]+);/)?.[1];
  assert.ok(sidebarActive && sidebarHover, "sidebar state tokens must be defined");
  assert.notEqual(sidebarActive, sidebarHover,
    "active navigation state must differ from hover");
  assert.match(css, /--surface-sidebar:\s*#fafafa;/, "the sidebar is a neutral light surface, not dark navy");
  assert.match(css, /--disabled-bg:\s*#e9edf4;/);
  assert.match(css, /--disabled-fg:\s*#5f6b7f;/);
  assert.match(css, /button:disabled,[\s\S]*?opacity:\s*1;/);
  assert.equal(css.includes("opacity: .55"), false, "disabled controls must not fade below contrast");
  assert.equal(css.includes("opacity: .5"), false, "table action disabled state must not use opacity");
});

test("A5: interaction feedback is short, pointer-gated and reduced-motion aware", async () => {
  const css = await stylesText();
  assert.match(css, /--ease-out:\s*cubic-bezier\(0\.23, 1, 0\.32, 1\);/);
  assert.match(css, /--dur-hover:\s*160ms;/);
  assert.match(css, /--dur-press:\s*120ms;/);
  assert.match(css, /@media \(hover: hover\) and \(pointer: fine\) \{/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{/);
  assert.match(css, /:where\(button\):active:not\(:disabled\):not\(\[aria-disabled="true"\]\) \{ transform: scale\(0\.97\); \}/);
  assert.match(css, /\.alias-table tbody tr:hover \{ background: var\(--surface-row-hover\); \}/);
  assert.match(css, /--surface-row-hover:\s*#f6f9ff;/);
  assert.match(css, /\.btn-danger:hover:not\(:disabled\):not\(\[aria-disabled="true"\]\)/);
  assert.match(css, /:where\(button:hover:not\(:disabled\):not\(\[aria-disabled="true"\]\)\)/);
  assert.match(css, /\.tag-option:hover \{ background: var\(--surface-muted\); \}/);
  assert.match(css, /--accent-soft-hover:\s*#e3eaf5;/);
  assert.equal(css.includes(".tag-chip-list button { cursor: pointer; }"), false);
  assert.equal(css.includes("transition: all"), false);
  assert.equal(css.includes("animation:"), false);
  assert.equal(css.includes("@keyframes"), false);
});

test("A4/A8 cleanup: one title rule, danger buttons share the control height, no duplicate disabled rule", async () => {
  const css = await stylesText();
  assert.match(css, /h1, \.page-title \{ font-size: var\(--font-page\); font-weight: 600; \}/);
  assert.match(css, /--font-page:\s*22px;/);
  assert.equal(/font-size/.test(ruleBody(css, ".page-title {")), false);
  assert.match(css, /\.btn-add-alias, \.btn-primary, \.btn-secondary, \.btn-ghost, \.btn-danger \{[^}]*min-height: var\(--control-h-md\);/);
  assert.equal(css.includes(".btn-add-alias:disabled { cursor: not-allowed; }"), false);
});

test("A7: Doctor findings draw their own disclosure chevron and flip it open", async () => {
  const css = await stylesText();
  assert.match(css, /\.finding summary::before \{/);
  assert.match(css, /\.finding summary::-webkit-details-marker \{ display: none; \}/);
  assert.match(css, /\.finding\[open\] > summary::before \{ transform: rotate\(45deg\); \}/);
});

test("A8: pages share one title scale, start position and header spacing", async () => {
  const css = await stylesText();
  assert.match(css, /h1, h2, h3, h4 \{ margin: 0; line-height: 1\.25; \}/);
  assert.match(css, /h1, \.page-title \{ font-size: var\(--font-page\); font-weight: 600; \}/);
  assert.match(css, /\.page-header \{[^}]*padding-top: var\(--space-1\);/);
  assert.match(css, /\.page-area > div > \.panel:first-child \{ margin-top: 0; \}/);
  assert.match(css, /\.shell-startup-banners \{ display: grid; gap: var\(--space-2-5\); padding: var\(--space-4\) var\(--space-8\) 0; \}/);
  const doctor = await source("DoctorPanel");
  const settings = await source("SettingsPanel");
  const shellWizard = await source("ShellSetupWizard");
  const pageHeader = await source("PageHeader");
  assert.ok(doctor.includes("<PageHeader") && doctor.includes('title={t("doctor.title")}') && doctor.includes("subtitle={t(\"doctor.subtitle\")}"));
  assert.ok(pageHeader.includes('<h1 id={titleId} className="page-title" tabIndex={-1} ref={titleRef}>{title}</h1>'));
  assert.ok(settings.includes('aria-labelledby="settings-title"'));
  assert.equal(settings.includes("<h1"), false, "the Settings panel must not render a duplicate page h1");
  assert.match(shellWizard, /<h2 id="shell-setup-title" className="modal-title" ref=\{titleRef\} tabIndex=\{-1\}>/);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /<main\s+id="main-content"\s+className=\{hasStartupNotices \? "page-area has-startup-notices" : "page-area"\}\s+ref=\{pageAreaRef\}\s+tabIndex=\{-1\}\s*>/);
  assert.match(app, /<PageHeader title=\{i18n\.t\("sync\.title"\)\} subtitle=\{i18n\.t\("sync\.subtitle"\)\} \/>/);
  assert.ok(app.includes('<PageHeader title={i18n.t("settings.title")} titleId="settings-title" />'));
  assert.ok(app.includes('data-testid="shell-setup-banner"'));
});

test("A9: each page has a focusable heading and navigation moves focus to it", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    'data-page="aliases"',
    'data-page="sync"',
    'data-page="doctor"',
    'data-page="settings"',
    "focusPageHeading.current = id !== page",
    "focusPageHeading.current = false",
    "pageAreaRef.current?.querySelector",
    "id=\"main-content\"",
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  const aliases = await source("AliasTable");
  assert.ok(aliases.includes("visually-hidden"));
});

test("A6: delete confirmation moves from inline arming to an AlertDialog", async () => {
  const table = await source("AliasTable");
  for (const fragment of [
    "onDelete?: (alias: AliasDto) => void",
    't("table.showDetails", { name: alias.name })',
    't("table.enabledSwitchAria"',
    "<Menu",
    'id: "delete"',
    "danger: true",
    "onDelete(alias)",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  for (const removed of ["deleteArming", "confirmDeleteDisabled", "pendingDeleteId", "confirmDeleteDisabled", "onKeyDown={pending"]) {
    assert.equal(table.includes(removed), false, `AliasTable still renders the removed inline delete flow: ${removed}`);
  }
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "const [pendingDelete, setPendingDelete] = useState<AliasDto | null>(null);",
    "const requestDelete = (alias: AliasDto) => {",
    "setPendingDelete(alias);",
    "const executeDelete = async (alias: AliasDto) => {",
    'tauriInvoke("delete_alias", { id: alias.id })',
    "onDelete={requestDelete}",
    "<ConfirmDialog",
    'title={t("table.deleteTitle", { name: pendingDelete.name })}',
    'description={t("table.deleteBody")}',
    'confirmLabel={t("table.deleteConfirm")}',
    "onConfirm={() => void executeDelete(pendingDelete)}",
    "onCancel={cancelDelete}",
    'testId="delete-alias-dialog"',
  ]) {
    assert.ok(app.includes(fragment), `App delete confirmation is missing ${fragment}`);
  }
  assert.equal(app.includes("DELETE_ARM_DELAY_MS"), false, "no 450ms arming delay remains");
  assert.equal(app.includes("deleteArmed"), false, "no inline arming state remains");
  const confirm = await source("ConfirmDialog");
  for (const fragment of [
    'role="alertdialog"', 'initialFocusRef={cancelRef}', "onRequestClose={onCancel}", "onCancel",
    'className={danger ? "btn-danger btn-danger-solid" : "btn-primary"}', "onClick={onConfirm}",
    "aria-busy={busy || undefined}", "disabled={busy}", "labelledBy={titleId}", "describedBy={descId}",
  ]) {
    assert.ok(confirm.includes(fragment), `ConfirmDialog is missing ${fragment}`);
  }
});

test("Modal owns Escape/overlay dismissal and delete no longer installs its own listeners", async () => {
  const table = await source("AliasTable");
  assert.equal(table.includes('document.addEventListener("keydown"'), false,
    "a table-level document listener would cancel dialogs from unrelated controls or hidden pages");
  assert.equal(table.includes("shouldCancelDeleteConfirm"), false);
  const modal = await source("Modal");
  for (const fragment of [
    'document.addEventListener("keydown", onKeyDown)',
    'document.removeEventListener("keydown", onKeyDown)',
    "if (event.defaultPrevented) return;",
    "if (isImeComposing(event)) return;",
    'if (event.key === "Escape") {',
    "if (busyRef.current) return;",
    "onRequestCloseRef.current?.();",
    "const onBackdropMouseDown = (event: MouseEvent<HTMLDivElement>) => {",
    "if (event.target === backdropRef.current) onRequestCloseRef.current?.();",
    "onMouseDown={onBackdropMouseDown}",
  ]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
});

test("Escape cancels a pending delete only from the visible pending action cell", () => {
  const base = { key: "Escape", inPendingActions: true, hidden: false };
  assert.equal(shouldCancelDeleteConfirm(base), true, "Escape inside the visible pending cell cancels");
  assert.equal(shouldCancelDeleteConfirm({ ...base, key: "Enter" }), false);
  assert.equal(shouldCancelDeleteConfirm({ ...base, key: "a" }), false);
  assert.equal(shouldCancelDeleteConfirm({ ...base, inPendingActions: false }), false,
    "Escape from the search box or any other control must not cancel a pending delete");
  assert.equal(shouldCancelDeleteConfirm({ ...base, hidden: true }), false,
    "hidden pages must not react to Escape");
  assert.equal(shouldCancelDeleteConfirm({ ...base, defaultPrevented: true }), false);
  assert.equal(shouldCancelDeleteConfirm({ ...base, inPendingActions: false, hidden: true }), false);
});

test("delete focus target picks the next row, then the previous one, then none", () => {
  assert.equal(nextDeleteFocusTarget(["a", "b", "c"], "a"), "b");
  assert.equal(nextDeleteFocusTarget(["a", "b", "c"], "b"), "c");
  assert.equal(nextDeleteFocusTarget(["a", "b", "c"], "c"), "b", "last row falls back to the previous row");
  assert.equal(nextDeleteFocusTarget(["a", "b"], "b"), "a");
  assert.equal(nextDeleteFocusTarget(["a"], "a"), null, "no sibling left -> caller fallback");
  assert.equal(nextDeleteFocusTarget([], "a"), null);
  assert.equal(nextDeleteFocusTarget(["a", "b"], "missing"), null);
});

test("successful delete moves focus to a sibling row, then the page-heading fallback", async () => {
  const table = await source("AliasTable");
  for (const fragment of [
    "deletedAliasId?: string | null",
    "onDeleteFocusFallback?: () => void",
    "previousAliasIds",
    "handledDeleteId",
    "rowActionButtons",
    "nextDeleteFocusTarget(previousIds, deletedAliasId)",
    "if (target?.isConnected) target.focus();",
    "else onDeleteFocusFallback?.();",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  assert.ok(table.includes("const focusWasLost = !active || active === document.body || !active.isConnected;"),
    "focus is only redirected when the deleted row dropped it");
  assert.ok(table.indexOf("if (!focusWasLost) return;") > table.indexOf("handledDeleteId.current = deletedAliasId;"),
    "a live focus elsewhere must not be stolen");
  assert.ok(table.indexOf("nextDeleteFocusTarget(previousIds, deletedAliasId)") < table.indexOf("if (target?.isConnected) target.focus();"),
    "the next row is computed before focusing it");
  assert.ok(table.indexOf("if (target?.isConnected) target.focus();") < table.indexOf("else onDeleteFocusFallback?.();"),
    "the heading fallback only runs when no sibling row action exists");
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "const [deletedAliasId, setDeletedAliasId]",
    "setDeletedAliasId(alias.id);",
    "deletedAliasId={deletedAliasId}",
    "onDeleteFocusFallback={focusAliasesTitle}",
    "const focusAliasesTitle = useCallback(() => { titleRef.current?.focus(); }, []);",
    "titleRef={titleRef}",
    "if (!deletedAliasId || aliases.length > 0) return;",
    "setDeletedAliasId(null);",
    "if (focusWasLost) titleRef.current?.focus();",
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
});

test("navigation, doctor rescan and settings discard keep focus predictable", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.ok(app.includes("focusPageHeading.current = id !== page;"),
    "clicking the current page must not leave a pending heading-focus flag");
  const doctor = await source("DoctorPanel");
  const reloadStart = doctor.indexOf("}, [reloadToken, refreshToken, active]);");
  assert.ok(reloadStart > 0);
  const reloadEffectStart = doctor.lastIndexOf("useEffect(() => {", reloadStart);
  const reloadEffect = doctor.slice(reloadEffectStart, reloadStart);
  for (const fragment of ["setCopyNotice(null);", "setCopyError(null);", "setCopiedKey(null);"]) {
    assert.ok(reloadEffect.includes(fragment), `Doctor reload effect must clear ${fragment}`);
  }
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "const discardConfirmRef = useRef<HTMLButtonElement | null>(null);",
    "const keepEditingRef = useRef<HTMLButtonElement | null>(null);",
    "const cancelButtonRef = useRef<HTMLButtonElement | null>(null);",
    "const reloadButtonRef = useRef<HTMLButtonElement | null>(null);",
    "const returnFocusRef = useRef<\"cancel\" | \"reload\" | null>(null);",
    "if (pendingDiscard) {",
    "keepEditingRef.current?.focus();",
    "if (target === \"cancel\") cancelButtonRef.current?.focus();",
    "else if (target === \"reload\") reloadButtonRef.current?.focus();",
    "const dismissDiscard = () => {",
    "if (pendingDiscard) returnFocusRef.current = pendingDiscard;",
    "onClick={dismissDiscard}",
    "ref={cancelButtonRef} onClick={requestCancel}",
    "ref={reloadButtonRef} onClick={requestReload}",
    "const activeElement = document.activeElement;",
    "const focusWasLost = !activeElement || activeElement === document.body || !activeElement.isConnected;",
    "if (focusWasLost) reloadButtonRef.current?.focus();",
    "returnFocusRef.current = \"cancel\";",
    "returnFocusRef.current = \"reload\";",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  assert.match(settings, /ref=\{discardConfirmRef\} className="btn-danger" onClick=\{confirmDiscard\}/);
  assert.equal(settings.includes("discardConfirmRef.current?.focus();"), false,
    "opening the destructive confirmation must not focus the destructive action");
  assert.match(settings, /ref=\{keepEditingRef\} className="btn-secondary" onClick=\{dismissDiscard\} disabled=\{busy\}>\s*\{t\("settings\.discardConfirmKeep"\)\}/);
  const dismissStart = settings.indexOf("onClick={dismissDiscard}");
  const dismissButton = settings.slice(settings.lastIndexOf("<button", dismissStart), settings.indexOf("</button>", dismissStart));
  assert.ok(dismissButton.includes('t("settings.discardConfirmKeep")'),
    "the confirmation close action uses its own label, not a second Cancel");
  assert.equal(dismissButton.includes('t("common.cancel")'), false);
});

test("A9: alias page errors use the shared error style and the tag input commits on blur", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /<p\s+ref=\{errorRef\}\s+className="form-error"\s+role="alert"\s+tabIndex=\{-1\}\s+data-testid="aliases-error"\s*>\s*\{error\.render\(language, t\)\}/);
  assert.ok(app.includes('className="form-error"'), "alias errors keep the shared error style");
  assert.equal(app.includes('{error && <p role="alert">{error}</p>}'), false);
  const tagInput = await source("TagInput");
  assert.ok(tagInput.includes("onBlur={add}"));
  assert.match(tagInput, /if \(!value\.trim\(\)\) \{\s*setValue\(""\);\s*return;\s*\}/);
});

test("A9: alias wizard handles Escape, narrows preview announcements, and labels remove controls", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const handleRequestClose = () => {",
    "if (saving) return;",
    "onRequestClose={handleRequestClose}",
    "onCancel()",
    "wizard.previewReady",
    'data-testid="wizard-preview-status"',
    'className="visually-hidden" role="status"',
    'className="field-label" htmlFor="alias-target-type"',
    'id="alias-target-type"',
    'className="field-label" htmlFor="alias-target"',
    'id="alias-target"',
    "wizard.removeRestrictionPathAria",
    "wizard.removeFixedArgumentAria",
    "wizard.removeEnvAria",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  const modal = await source("Modal");
  for (const fragment of ['event.key === "Escape"', "busyRef.current", "onRequestCloseRef.current?.()", "onMouseDown={onBackdropMouseDown}"]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
  assert.equal(wizard.includes('aria-live="polite"'), false,
    "the preview code must not be one large live region");
  assert.equal(/<label className="field">\s*<span title=\{targetTypeHint\}>/.test(wizard), false,
    "hint text must not be nested inside the target-type label");
});

test("A9: settings reload and cancel ask before discarding an unsaved draft", async () => {
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "pendingDiscard",
    "draftDirty",
    "requestCancel",
    "requestReload",
    "confirmDiscard",
    't("settings.discardConfirm")',
    't("settings.discardConfirmKeep")',
    't("settings.discardConfirmAction")',
    'data-testid="settings-discard-confirm"',
    "onClick={requestCancel}",
    "onClick={requestReload}",
    't("common.cancel")',
    "setDraft({ ...loaded })",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
});

test("A9: the document starts in the default English language", async () => {
  const html = await readFile(new URL("../index.html", import.meta.url), "utf8");
  assert.match(html, /<html lang="en">/);
  assert.equal(html.includes('lang="zh-CN"'), false);
});

test("A10: copy confirmation renders next to its trigger in Doctor and Sync", async () => {
  const doctor = await source("DoctorPanel");
  assert.ok(doctor.includes("const copyFeedback = (key: string)"));
  assert.ok(doctor.includes('className="copy-feedback"'));
  assert.ok(doctor.includes("copyFeedback(`suggestion-${index}`)"));
  assert.ok(doctor.includes("copyFeedback(`override-${index}`)"));
  assert.equal(doctor.includes('<p className="hint" role="status">{copyNotice}</p>'), false,
    "copy confirmation must not sit at the bottom of the panel");
  const generated = await source("GeneratedFilePanel");
  assert.ok(generated.includes("copiedKey"));
  assert.ok(generated.includes("const copyFeedback = (key: string)"));
  assert.ok(generated.includes('copyFeedback("preview")'));
  assert.ok(generated.includes('copyFeedback("reload")'));
  assert.ok(generated.includes("copyFeedback(`shell-${result.shell}`)"));
  assert.equal(generated.includes('<p className="hint" role="status">{copied}</p>'), false,
    "copy confirmation must not sit at the bottom of the panel");
});

test("B3: alias draft issues map every validation failure to its field", () => {
  // baseAlias() uses a Windows working directory, so pin the platform instead
  // of relying on the host detected by detectPathPlatform().
  const windows = { platform: "windows" as const };
  assert.deepEqual(aliasDraftIssues(baseAlias(), "en", windows), []);
  const invalid = {
    ...baseAlias(),
    name: "",
    executable: "  ",
    shells: [],
    target_type: "raw_shell_command",
    restriction: { mode: "whitelist" as const, paths: [] },
  };
  const issues = aliasDraftIssues(invalid, "en", windows);
  assert.deepEqual(issues.map((issue) => issue.field), [
    "name", "executable", "shells", "target_type", "restriction",
  ]);
  assert.deepEqual(issues.map((issue) => issue.message), validateAliasDraft(invalid, "en", windows));
  assert.match(issues[0].message, /Name must start/);
  assert.match(issues[1].message, /required/);
  assert.match(issues[2].message, /at least one shell/);
  assert.match(issues[3].message, /not supported/);
  assert.match(issues[4].message, /at least one absolute directory/);

  const relative = aliasDraftIssues({
    ...baseAlias(),
    restriction: { mode: "blacklist", paths: ["relative"] },
  }, "en", windows);
  assert.deepEqual(relative.map((issue) => issue.field), ["restriction"]);
  assert.match(relative[0].message, /absolute path/);

  const missingType = aliasDraftIssues({ ...baseAlias(), target_type: "" }, "en", windows);
  assert.deepEqual(missingType.map((issue) => issue.field), ["target_type"]);
  assert.match(missingType[0].message, /Select a target type/);

  const zh = aliasDraftIssues({ ...baseAlias(), name: "" }, "zh", windows);
  assert.equal(zh.length, 1);
  assert.equal(zh[0].field, "name");
  assert.match(zh[0].message, /名称必须/);

  assert.deepEqual(aliasDraftIssues({ ...baseAlias(), restriction: null }, "en", windows), []);
});

test("B2: focus trap helper wraps only at the trapped set boundaries", () => {
  assert.equal(resolveFocusTrapIndex({ currentIndex: 0, count: 0, shiftKey: false }), null);
  assert.equal(resolveFocusTrapIndex({ currentIndex: -1, count: 2, shiftKey: false }), 0);
  assert.equal(resolveFocusTrapIndex({ currentIndex: -1, count: 2, shiftKey: true }), 1);
  assert.equal(resolveFocusTrapIndex({ currentIndex: 0, count: 2, shiftKey: false }), null);
  assert.equal(resolveFocusTrapIndex({ currentIndex: 0, count: 2, shiftKey: true }), 1);
  assert.equal(resolveFocusTrapIndex({ currentIndex: 1, count: 2, shiftKey: false }), 0);
  assert.equal(resolveFocusTrapIndex({ currentIndex: 1, count: 2, shiftKey: true }), null);
  assert.equal(resolveFocusTrapIndex({ currentIndex: 0, count: 1, shiftKey: false }), 0,
    "a single trapped control wraps to itself");
  assert.equal(resolveFocusTrapIndex({ currentIndex: 0, count: 1, shiftKey: true }), 0);
});

test("B3: wizard focuses a scrollable summary and links inline field errors", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "aliasDraftIssues",
    "errorSummaryRef",
    'data-testid="wizard-error-summary"',
    "tabIndex={-1}",
    "summary.focus({ preventScroll: true })",
    'summary.scrollIntoView?.({ block: "center" })',
    "setErrorFocusToken((value) => value + 1)",
    "fieldErrors",
    "aria-invalid={nameError ? true : undefined}",
    'aria-describedby={nameError ? "alias-name-error" : undefined}',
    'id="alias-name-error"',
    'className="field-error"',
    'aria-invalid={fieldErrors.executable ? true : undefined}',
    'id="alias-target-error"',
    'aria-invalid={fieldErrors.target_type ? true : undefined}',
    'id="alias-target-type-error"',
    'aria-describedby={fieldErrors.shells ? "alias-shells-error" : undefined}',
    'id="alias-shells-error"',
    'aria-invalid={fieldErrors.restriction || restrictionPathInvalid ? true : undefined}',
    'id="alias-restriction-error"',
    'role="alert"',
    "wizard.unableToSave",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  assert.equal(
    wizard.includes("aria-invalid={Boolean(error) && !/^[A-Za-z_][A-Za-z0-9_-]{0,63}$/.test(draft.name)}"),
    false,
    "anonymous error state must be replaced by per-field validation state",
  );
  const css = await stylesText();
  assert.match(ruleBody(css, ".field-error {"), /color:\s*var\(--danger-strong\);/);
  assert.match(css, /--danger-strong:\s*#8a2318;/);
});

test("B4: design tokens cover colours, radii, type scale, spacing and motion", async () => {
  const css = await stylesText();
  const rootEnd = css.indexOf("}", css.indexOf(":root {")) + 1;
  assert.ok(rootEnd > 0, "styles.css must define a :root token block");
  const root = css.slice(0, rootEnd);
  const rules = css.slice(rootEnd);
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(rules), false,
    "raw hex colours must live in :root tokens");
  assert.equal(/rgba?\(/.test(rules), false,
    "raw shadows/overlays must live in :root tokens");
  assert.equal(/border-radius:\s*\d/.test(rules), false,
    "border radii must use shape tokens");
  assert.equal(/font-size:\s*\d/.test(rules), false,
    "font sizes must use the type scale");
  const defined = new Set([...root.matchAll(/--([a-z0-9-]+)\s*:/g)].map((match) => match[1]));
  const used = new Set([...rules.matchAll(/var\(--([a-z0-9-]+)\)/g)].map((match) => match[1]));
  assert.ok(used.size > 20, "rules should consume the token layer");
  for (const name of used) assert.ok(defined.has(name), `undefined CSS variable --${name}`);
  for (const name of [
    "surface-page", "surface-raised", "text", "text-muted", "border", "accent",
    "danger", "warning", "success", "info", "focus-ring", "radius-sm", "space-4", "font-md",
  ]) {
    assert.ok(defined.has(name), `missing core token --${name}`);
  }
});

test("B5: row actions dedupe in-flight work per alias", () => {
  const empty: Record<string, "toggle" | "delete"> = {};
  const toggled = claimAliasBusy(empty, "a", "toggle");
  assert.deepEqual(toggled, { a: "toggle" });
  assert.equal(claimAliasBusy(toggled!, "a", "delete"), null, "the same row cannot start a second action");
  assert.equal(claimAliasBusy(toggled!, "a", "toggle"), null);
  const two = claimAliasBusy(toggled!, "b", "delete");
  assert.deepEqual(two, { a: "toggle", b: "delete" }, "different rows may run concurrently");
  assert.equal(releaseAliasBusy(two!, "missing"), two, "releasing an unknown row is a no-op");
  assert.deepEqual(releaseAliasBusy(two!, "a"), { b: "delete" });
  assert.deepEqual(releaseAliasBusy(releaseAliasBusy(two!, "a"), "b"), {});
  assert.deepEqual(empty, {}, "helpers must not mutate the previous map");
});

test("B5: rows disable actions, show busy copy and focus the shared error", async () => {
  const table = await source("AliasTable");
  for (const fragment of [
    "busyAliases?: Record<string, AliasRowAction>",
    "searching?: boolean",
    "aria-busy={searching || undefined}",
    "const rowBusy = busyAliases[alias.id]",
    'const toggling = rowBusy === "toggle"',
    "aria-busy={rowBusy ? true : undefined}",
    "busy={toggling}",
    "busy={toggling || rowBusy === \"delete\"}",
    't(toggling ? "table.updating" : "table.deleting")',
    "disabled={Boolean(rowBusy)}",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  const menu = await source("Menu");
  for (const fragment of ["aria-busy={busy || undefined}", "aria-haspopup=\"menu\"", "role=\"menu\"", "role=\"menuitem\""]) {
    assert.ok(menu.includes(fragment), `Menu is missing ${fragment}`);
  }
  assert.ok((table.match(/disabled=\{Boolean\(rowBusy\)\}/g) || []).length >= 3,
    "switch, edit and menu controls are all gated while a row action runs");

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "busyAliasesRef",
    "const [busyAliases, setBusyAliases]",
    "const [searching, setSearching]",
    "claimAliasBusy",
    "releaseAliasBusy",
    'if (!claimRowBusy(alias.id, "toggle")) return;',
    'if (!claimRowBusy(alias.id, "delete")) return;',
    "if (busyAliasesRef.current[alias.id]) return;",
    "const [loadingReason, setLoadingReason] = useState<\"search\" | \"refresh\" | null>(null);",
    "lastFilters",
    "filtersChanged",
    "setSearching(true);",
    "setLoadingReason(filtersChanged ? \"search\" : \"refresh\");",
    "setSearching(false);",
    "setLoadingReason(null);",
    "busyAliases={busyAliases}",
    "searching={searching}",
    'data-testid="alias-search-status"',
    'data-testid="aliases-error"',
    "alert.focus({ preventScroll: true })",
    'alert.scrollIntoView?.({ block: "nearest" })',
    "if (errorFocusToken === 0) return;",
    "showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)));",
    "setAliasEnabledArgs(alias.id, !alias.enabled)",
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  const deleteStart = app.indexOf("const executeDelete = async");
  const deleteBody = app.slice(deleteStart, app.indexOf("const requestDelete =", deleteStart));
  assert.ok(deleteStart > 0 && deleteBody.indexOf('claimRowBusy(alias.id, "delete")') < deleteBody.indexOf('await tauriInvoke("delete_alias"'),
    "delete must be claimed before the command is sent");
  const toggleStart = app.indexOf("const toggleEnabled = async");
  const toggleBody = app.slice(toggleStart, app.indexOf("const filtered =", toggleStart));
  assert.ok(toggleStart > 0 && toggleBody.indexOf('claimRowBusy(alias.id, "toggle")') < toggleBody.indexOf('await tauriInvoke("set_alias_enabled"'),
    "toggle must be claimed before the command is sent");
  assert.equal(toggleBody.includes('tauriInvoke("update_alias"'), false,
    "enable/disable uses the flag-only command so legacy relative cwd records stay manageable");

  const banner = await source("ShellStartupBanner");
  for (const fragment of [
    'busy === "reenable-invalid" ? t("shellSetup.reenabling")',
    'busy === "detected" ? t("shellSetup.enablingDetected")',
    'busy === "detected-ignore" ? t("shellSetup.ignoringDetected")',
    'aria-busy={busy === "reenable-invalid" || undefined}',
    'aria-busy={busy === "detected" || undefined}',
    'aria-busy={busy === "detected-ignore" || undefined}',
  ]) {
    assert.ok(banner.includes(fragment), `ShellStartupBanner is missing ${fragment}`);
  }

  const css = await stylesText();
  assert.match(ruleBody(css, ".status-text.is-busy {"), /color:\s*var\(--text-muted\);/);
});

test("B7: in-progress copy stays on the primary action", async () => {
  const wizard = await source("AliasWizard");
  assert.equal(wizard.includes('{saving ? t("common.saving") : t("common.cancel")}'), false,
    "Cancel must keep its label while saving");
  assert.match(wizard, /onClick=\{requestCancel\} disabled=\{saving\}>\s*\{t\("common\.cancel"\)\}\s*<\/button>/);
  assert.ok(wizard.includes("{saving ? t(\"common.saving\") : (initial ? t(\"wizard.saveChanges\") : t(\"wizard.saveAlias\"))}"));
  assert.ok(wizard.includes("onClick={save} disabled={saving} aria-busy={saving}"));

  const importer = await source("ImportPanel");
  assert.match(importer, /onClick=\{close\} disabled=\{busy === "confirm"\}>\s*\{t\("common\.cancel"\)\}\s*<\/button>/);
  assert.equal(importer.includes('{busy === "confirm" ? t("import.importingShort") : t("common.cancel")}'), false,
    "Cancel must keep its label while importing");
  assert.match(importer, /onClick=\{\(\) => void confirm\(\)\}[^>]*aria-busy=\{busy === "confirm"\}[^>]*>\s*\{busy === "confirm"\s*\?\s*t\("import\.importingShort"\)\s*:\s*t\("import\.importButton", \{ count: counts\?\.imported \?\? 0 \}\)\}/);
});

test("M-12 fix: Reload latest propagates the fresh revision so the next save succeeds", () => {
  const original = { ...baseAlias(), revision: 1, description: "dialog snapshot" };
  const reloaded = { ...original, revision: 3, description: "changed by CLI" };
  // The user edits after reloading; the payload must use the reloaded revision.
  const edited = { ...reloaded, description: "my edit" };
  const payload = mergeEditedAlias(reloaded, edited);
  assert.equal(payload.revision, 3, "reload latest must save with the fresh revision");
  assert.equal(payload.description, "my edit");
  // Using the stale dialog snapshot is what caused the second conflict.
  assert.equal(mergeEditedAlias(original, edited).revision, 1);
});

test("M-12 fix: AliasWizard reports reloaded records and App refreshes its wizard snapshot", async () => {
  const wizard = await source("AliasWizard");
  assert.ok(wizard.includes("onReloaded?: (alias: AliasDto) => void;"));
  assert.ok(wizard.includes("onReloaded?.(next);"));
  assert.ok(
    wizard.indexOf("onReloaded?.(next);") < wizard.indexOf("setDraft(next);"),
    "the owner must receive the fresh record before the draft is replaced",
  );
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliases = app.slice(app.indexOf("export function AliasesPage"), app.indexOf("export function PlaceholderPage"));
  assert.ok(aliases.includes("onReloaded={(reloaded) => setWizard((current) => ("));
  assert.ok(aliases.includes("{ mode: \"edit\", alias: reloaded }"));
  assert.ok(aliases.includes("mergeEditedAlias(wizard.alias, draft)"),
    "save still merges against the owner snapshot, now refreshed by onReloaded");
});

test("B3 follow-up: failed saves focus the error or blocking preflight summary", async () => {
  const okPreflight = { ok: true, problems: [] };
  const blockedPreflight = {
    ok: false,
    problems: [{ shell: "bash", code: "shell_disabled", message: "disabled", loaderTarget: null }],
  };
  assert.equal(aliasSaveFocusTarget({ error: null, preflight: null }), null);
  assert.equal(aliasSaveFocusTarget({ error: null, preflight: okPreflight }), null);
  assert.equal(aliasSaveFocusTarget({ error: null, preflight: blockedPreflight }), "preflight");
  assert.equal(aliasSaveFocusTarget({ error: "boom", preflight: null }), "error");
  assert.equal(aliasSaveFocusTarget({ error: "boom", preflight: blockedPreflight }), "error",
    "error copy must stay the focus target when preflight also blocks");

  const wizard = await source("AliasWizard");
  for (const fragment of [
    "aliasSaveFocusTarget",
    "const preflightRef = useRef<HTMLDivElement | null>(null);",
    "ref={preflightRef}",
    'role="alert"',
    'data-testid="alias-preflight-block"',
    'const [errorFocusTarget, setErrorFocusTarget] = useState<AliasSaveFocusTarget>("error")',
    'const summary = conflict',
    '? conflictRef.current',
    ': errorFocusTarget === "preflight"',
    'data-testid="wizard-conflict-banner"',
    'reloadLatest',
    'list_aliases',
    'setErrorFocusTarget("error")',
    "const focusTarget = aliasSaveFocusTarget(result);",
    "setErrorFocusTarget(focusTarget);",
    "summary.focus({ preventScroll: true })",
    'summary.scrollIntoView?.({ block: "center" })',
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  assert.match(wizard, /<div\s+ref=\{preflightRef\}\s+className="preflight-block"\s+role="alert"\s+tabIndex=\{-1\}\s+data-testid="alias-preflight-block"/);
  assert.ok(
    wizard.indexOf("setConflict(localized((lang) => aliasSaveErrorMessage(result.error, lang)))") < wizard.indexOf("const focusTarget = aliasSaveFocusTarget(result);"),
    "error/conflict copy must be stored before selecting the focus target",
  );
  assert.ok(
    wizard.indexOf("setPreflight(result.preflight);") < wizard.indexOf("const focusTarget = aliasSaveFocusTarget(result);"),
    "preflight state must be stored before selecting the focus target",
  );
});

test("B5 follow-up: toggle focus returns only when the row is idle and focus was lost", async () => {
  const base = { stillBusy: false, connected: true, disabled: false, activeIsBody: true };
  assert.equal(shouldRestoreRowFocus(base), true);
  assert.equal(shouldRestoreRowFocus({ ...base, stillBusy: true }), false);
  assert.equal(shouldRestoreRowFocus({ ...base, connected: false }), false);
  assert.equal(shouldRestoreRowFocus({ ...base, disabled: true }), false);
  assert.equal(shouldRestoreRowFocus({ ...base, activeIsBody: false }), false,
    "focus moved elsewhere must never be stolen");

  const table = await source("AliasTable");
  for (const fragment of [
    "toggleFocusRef",
    "shouldRestoreRowFocus",
    'if (document.activeElement === button)',
    "toggleFocusRef.current = { id: alias.id, element: button }",
    "pending.element.focus()",
    "}, [busyAliases]);",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  assert.ok(
    table.indexOf("toggleFocusRef.current = { id: alias.id, element: button }") < table.indexOf("onToggle(alias)"),
    "the focused toggle must be captured before the request starts",
  );
});

test("lib helpers keep their documentation attached to the right declarations", async () => {
  const lib = (await readFile(new URL("./lib.ts", import.meta.url), "utf8")).replace(/\r\n/g, "\n");
  assert.match(lib, /\/\*\*\n \* Index a modal focus trap[^]*?\*\/\nexport function resolveFocusTrapIndex/);
  assert.equal(/\/\*\*\n \* Index a modal focus trap[^]*?\*\/\nexport type AliasRowAction/.test(lib), false,
    "the focus-trap docs must not attach to the row action type");
  assert.match(lib, /\/\*\* Per-row action tracked[^]*?\*\/\nexport type AliasRowAction/);
});

test("C1/C2: desktop shell uses a 240px sidebar, sidebar status popover, and wide content cap", async () => {
  const css = await stylesText();
  const layout = ruleBody(css, ".app-layout {");
  assert.match(layout, /height:\s*100vh;/);
  assert.match(layout, /overflow:\s*hidden;/);
  const main = ruleBody(css, ".main-content {");
  assert.match(main, /overflow:\s*hidden;/);
  assert.match(main, /min-height:\s*0;/);
  assert.equal(main.includes("overflow-y: auto"), false, "the scroll area stays inside main-scroll");
  const scroller = ruleBody(css, ".main-scroll {");
  assert.match(scroller, /flex:\s*1;/);
  assert.match(scroller, /min-height:\s*0;/);
  assert.match(scroller, /overflow-x:\s*hidden;/);
  assert.match(scroller, /overflow-y:\s*auto;/);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /<div className="main-content">\s*<div className="main-scroll">/);
  assert.equal(app.includes("<StatusDrawer"), false, "the bottom status drawer is removed");
  assert.ok(app.includes("<SidebarStatus status={status} error={statusError} shellHealth={shellHealth} />"),
    "version/shell/config live in the sidebar footer popover");
  assert.ok(app.includes("shellHealth={footerShellHealth(shellState)}"));
  assert.ok(app.includes('data-testid="sidebar-status"') && app.includes('data-testid="status-popover"'));
  const sidebar = ruleBody(css, ".sidebar {");
  assert.match(sidebar, /display:\s*flex;/);
  assert.match(sidebar, /flex-direction:\s*column;/);
  assert.match(sidebar, /overflow-y:\s*auto;/);
  assert.match(sidebar, /width:\s*240px;/);
  assert.match(css, /html, body, #root \{[^}]*height:\s*100%;/);
  assert.match(css, /--content-max:\s*1400px;/);
  const content = ruleBody(css, ".page-area > div {");
  assert.match(content, /max-width:\s*var\(--content-max\);/);
  assert.match(content, /margin-inline:\s*auto;/);
  // Banners share the centered content width instead of spanning maximized windows.
  assert.match(css, /\.shell-startup-banners \{ width: 100%; max-width: calc\(var\(--content-max\) \+ 2 \* var\(--space-8\)\); margin-inline: auto; flex: 0 0 auto; \}/);
  // Tables keep their own horizontal scroll and compact windows stack at 900px.
  assert.match(css, /\.table-scroll \{ width: 100%; overflow: visible;/);
  assert.match(ruleBody(css, ".alias-table thead th {"), /position:\s*sticky;/);
  const compact = css.slice(css.indexOf("@media (max-width: 900px)"));
  assert.match(compact, /\.app-layout \{ flex-direction: column; \}/);
});
test("C3: hint copy uses a legible size and a higher-contrast muted token", async () => {
  const css = await stylesText();
  const hint = ruleBody(css, ".hint {");
  assert.match(hint, /font-size:\s*var\(--font-sm\);/);
  assert.match(hint, /color:\s*var\(--text-hint\);/);
  assert.match(hint, /line-height:\s*1\.45;/);
  assert.match(css, /--text-hint:\s*#4f5b75;/);
  assert.match(css, /--font-sm:\s*13px;/);
  assert.equal(/font-size:\s*var\(--font-xs\)/.test(hint), false, "hint copy must not stay on the 12px scale");
  const warning = ruleBody(css, ".hint.warning {");
  assert.match(warning, /color:\s*var\(--warning\);/);
});

test("C5: long paths and messages wrap inside panels, findings, shell results, notes and report cards", async () => {
  const css = await stylesText();
  for (const selector of [".panel {", ".finding-body {", ".boundary-note {", ".report-card {"]) {
    assert.match(ruleBody(css, selector), /overflow-wrap:\s*anywhere;/, `${selector} must wrap long tokens`);
  }
  assert.match(ruleBody(css, ".shell-preview, .shell-result {"), /overflow-wrap:\s*anywhere;/);
  assert.match(ruleBody(css, ".shell-result ul {"), /overflow-wrap:\s*anywhere;/);
  // Tables keep their own opt-out so short cells are not letter-wrapped.
  assert.ok(css.includes(".alias-table th, .alias-table td { overflow-wrap: normal; }"), "tables keep their own opt-out");
});
test("C6: glyph symbols used as icons are replaced by inline SVG icons", async () => {
  const icon = await source("Icon");
  for (const fragment of [
    "<svg", 'aria-hidden="true"', 'focusable="false"', 'viewBox="0 0 16 16"',
    '"chevron-up"', '"chevron-down"', '"terminal"', '"plus"', '"x"', '"upload"',
  ]) {
    assert.ok(icon.includes(fragment), `Icon is missing ${fragment}`);
  }
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const tagInput = await source("TagInput");
  for (const glyph of ["☰", "▲", "▼", "×"]) {
    assert.equal(app.includes(glyph), false, `App must not draw the ${glyph} glyph`);
    assert.equal(tagInput.includes(glyph), false, `TagInput must not draw the ${glyph} glyph`);
  }
  assert.ok(app.includes('<Icon name="terminal"'));
  assert.ok(app.includes('<Icon name="plus"'));
  assert.ok(app.includes('<Icon name={open ? "chevron-down" : "chevron-up"}'));
  assert.ok(tagInput.includes('<Icon name="x"'));
  const css = await stylesText();
  assert.match(ruleBody(css, ".icon {"), /display:\s*inline-block;/);
});

test("C8: sidebar status popover uses description-list semantics and no nested buttons", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const start = app.indexOf("function SidebarStatus");
  const end = app.indexOf("function Sidebar(", start);
  assert.ok(start >= 0 && end > start, "SidebarStatus source must be present");
  const popover = app.slice(start, end);
  assert.ok(popover.includes('data-testid="sidebar-status"'));
  assert.ok(popover.includes('data-testid="status-popover"'));
  for (const fragment of [
    'aria-haspopup="dialog"', "aria-expanded={open}", 'role="dialog"', "aria-label={t(\"status.openDetails\")}",
    '<dl className="status-popover-grid">', '<dt className="status-label">', '<dd className="status-value">',
    't("status.version")', 't("status.shell")', 't("status.configDir")',
    't("status.copyConfigPath")', 't("status.openConfigFolder")', "open_config_dir",
    'className="status-unavailable" role="alert"', "statusShellText(status, language)",
  ]) {
    assert.ok(popover.includes(fragment), `SidebarStatus is missing ${fragment}`);
  }
  assert.equal(popover.includes('<button className="sidebar-status-button"><button'), false,
    "the status trigger is not nested inside another interactive control");
  const doctor = await source("DoctorPanel");
  assert.ok(doctor.includes('<div className="severity-summary" role="group" aria-label={t("doctor.severityCounts")}>'));
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes('<div className="risk-summary" role="group" aria-label={t("uninstall.riskSummary")}>'));
  const facet = await source("TagFacet");
  assert.ok(facet.includes('role="group"'));
  assert.ok(facet.includes('aria-label={t("aliases.tagFilters")}'));
});

test("C9: wizard preview heading and action have distinct names; readonly cursor is neutral", async () => {
  const wizard = await source("AliasWizard");
  assert.ok(wizard.includes('<h4>{t("wizard.preview")}</h4>'));
  assert.ok(wizard.includes('t("wizard.renderPreview")'));
  assert.equal(wizard.includes('{previewing ? t("wizard.rendering") : t("wizard.preview")}'), false,
    "the preview action must not share its label with the preview heading");
  const css = await stylesText();
  assert.match(ruleBody(css, "input[readonly] {"), /cursor:\s*default;/);
  assert.equal(ruleBody(css, "input[readonly] {").includes("not-allowed"), false);
});
test("C4: ImportPanel styles a visible picker button around the real file input", async () => {
  const importer = await source("ImportPanel");
  for (const fragment of [
    'id="import-file-input"', 'type="file"', 'accept=".json,.toml"', 'className="visually-hidden"',
    "file-picker-control", "file-picker-button", 'id="import-file-choose"', 'type="button"',
    "onClick={() => void chooseFile()}", "ref={chooseButtonRef}", "disabled={busy !== null}",
    "tabIndex={-1}", 'aria-hidden="true"',
    't("import.chooseFile")', 't("import.noFile")', '<Icon name="upload" size={16} />',
    'id="import-file-name"', 'data-testid="import-file-name"', 'aria-describedby="import-file-label import-file-name"',
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel is missing ${fragment}`);
  }
  assert.equal(importer.includes('<label className="field file-picker">'), false,
    "the picker must not wrap the button label in another label");
  assert.equal(importer.includes('htmlFor="import-file-input"'), false,
    "the visible Choose file control must be a real button, not a label on a hidden input");
  const chooseStart = importer.indexOf('id="import-file-choose"');
  const chooseButton = importer.slice(importer.lastIndexOf("<button", chooseStart), importer.indexOf("</button>", chooseStart));
  assert.ok(chooseButton.includes('t("import.chooseFile")'),
    "the Choose file button must keep its visible, readable label");
  assert.ok(chooseButton.includes("chooseFile()"),
    "activating Choose file must run the native picker handler");
  const css = await stylesText();
  assert.match(ruleBody(css, ".file-picker-control {"), /display:\s*flex;/);
  assert.match(css, /\.file-picker-control:focus-within \.file-picker-button \{ outline: 3px solid var\(--focus-ring\); outline-offset: 2px; \}/);
  const disabled = ruleBody(css, ".file-picker-button.is-disabled {");
  assert.match(disabled, /cursor:\s*not-allowed;/);
  assert.match(disabled, /background:\s*var\(--disabled-bg\);/);
});
test("Import Choose file uses the native Tauri picker with a browser input fallback", async () => {
  const importer = await source("ImportPanel");
  for (const fragment of [
    "isTauriRuntime",
    "normalizePickedImportFile",
    'tauriInvoke("import_pick_file")',
    "if (!isTauriRuntime()) {",
    "inputRef.current?.click();",
    "previewPickedFile(selected.name, content, token)",
    "previewPickedFile(picked.name, picked.content, token)",
    "const chooseButtonRef = useRef<HTMLButtonElement | null>(null);",
    "target: chooseButtonRef.current,",
    "focusRef.current = {",
    'setBusy("picking");',
    'setBusy("preview");',
    '"import.picking"',
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel native picker wiring is missing ${fragment}`);
  }
  const chooseStart = importer.indexOf("const chooseFile = async");
  assert.ok(chooseStart > 0);
  const chooseBody = importer.slice(chooseStart, importer.indexOf("const confirm = async", chooseStart));
  const fallbackAt = chooseBody.indexOf("if (!isTauriRuntime()) {");
  const inputClickAt = chooseBody.indexOf("inputRef.current?.click();");
  const nativeAt = chooseBody.indexOf('tauriInvoke("import_pick_file")');
  assert.ok(fallbackAt >= 0 && inputClickAt > fallbackAt && nativeAt > inputClickAt,
    "browser fallback clicks the hidden input; Tauri uses the native command");
  assert.ok(chooseBody.slice(fallbackAt, fallbackAt + 140).includes("return;"),
    "the browser fallback returns before calling the native command");
  const pickingAt = chooseBody.indexOf('setBusy("picking");');
  const afterNative = chooseBody.indexOf('setBusy("preview");', nativeAt);
  assert.ok(pickingAt >= 0 && pickingAt < nativeAt,
    "F2-10: the picking state is set before awaiting the native dialog");
  assert.ok(afterNative > nativeAt
      && afterNative < chooseBody.indexOf("previewPickedFile(picked.name", nativeAt),
    "F2-10: the reading/validating state starts only after a file was picked");
  const selectStart = importer.indexOf("const selectFile = async");
  const selectBody = importer.slice(selectStart, chooseStart);
  assert.ok(selectBody.includes("await selected.text()"),
    "the hidden input fallback still reads the browser File");
  assert.ok(selectBody.includes("previewPickedFile(selected.name, content, token)"),
    "both pickers share the same preview/validation flow");

  const main = await readFile(new URL("../../src-tauri/src/main.rs", import.meta.url), "utf8");
  assert.ok(main.includes("commands::import_pick_file"), "import_pick_file must be registered");
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  const normalizedCommands = commands.replaceAll(String.fromCharCode(13), "");
  assert.ok(
    normalizedCommands.includes(
      "#[tauri::command(async)]" + String.fromCharCode(10) + "pub fn import_pick_file",
    ),
    "import_pick_file runs off the UI thread",
  );
  assert.ok(commands.includes("rfd::FileDialog::new()") && commands.includes("read_picked_import_file"),
    "the native command uses rfd and the validated file reader");
});

test("Tauri runtime detection and picked import response normalize defensively", () => {
  const scope = globalThis as Record<string, unknown>;
  const savedIsTauri = scope.isTauri;
  const savedInternals = scope.__TAURI_INTERNALS__;
  try {
    delete scope.isTauri;
    delete scope.__TAURI_INTERNALS__;
    assert.equal(isTauriRuntime(), false, "plain browsers use the input fallback");
    scope.isTauri = true;
    assert.equal(isTauriRuntime(), true);
    delete scope.isTauri;
    scope.__TAURI_INTERNALS__ = {};
    assert.equal(isTauriRuntime(), true);
  } finally {
    if (savedIsTauri === undefined) delete scope.isTauri; else scope.isTauri = savedIsTauri;
    if (savedInternals === undefined) delete scope.__TAURI_INTERNALS__; else scope.__TAURI_INTERNALS__ = savedInternals;
  }
  assert.equal(normalizePickedImportFile(null), null);
  assert.equal(normalizePickedImportFile(undefined), null);
  assert.equal(normalizePickedImportFile("path"), null);
  assert.equal(normalizePickedImportFile({ name: "a.json" }), null);
  assert.equal(normalizePickedImportFile({ name: "a.json", content: 1 }), null);
  assert.deepEqual(normalizePickedImportFile({ name: "a.json", content: "{}", extra: true }), { name: "a.json", content: "{}" });
});

test("native import picker errors map internal codes to localized copy without leaking paths", () => {
  assert.equal(
    pickedImportErrorMessage("import_invalid_file:notes.txt", "en"),
    "Choose a .json or .toml file. Selected: notes.txt",
  );
  assert.equal(
    pickedImportErrorMessage(String.raw`import_invalid_file:C:\secret\notes.txt`, "zh"),
    "请选择 .json 或 .toml 文件。所选文件：notes.txt",
    "only the basename is echoed, never the directory",
  );
  for (const [reason, language, pattern, name] of ([
    ["import_too_large:big.json", "en", /16 MiB/, "big.json"],
    ["import_too_large:big.json", "zh", /16 MiB/, "big.json"],
    ["import_unreadable:bad.json: file is not valid UTF-8", "en", /UTF-8/, "bad.json"],
    ["import_unreadable:bad.json: permission denied", "zh", /UTF-8/, "bad.json"],
  ] as Array<[string, "en" | "zh", RegExp, string]>)) {
    const message = pickedImportErrorMessage(reason, language);
    assert.doesNotMatch(message, /^import_/, `${reason} must not show the internal code`);
    assert.ok(message.includes(name), "the failed file name is preserved so the user can identify it");
    assert.doesNotMatch(message, /secret|C:\\/i, "full paths are never echoed");
    assert.match(message, pattern);
    assert.notEqual(message, reason);
  }
  assert.notEqual(
    pickedImportErrorMessage("import_too_large:big.json", "en"),
    pickedImportErrorMessage("import_too_large:big.json", "zh"),
    "Chinese and English copy differ",
  );
  assert.equal(
    pickedImportErrorMessage("some other backend failure", "en"),
    "some other backend failure",
    "unknown errors stay visible",
  );
});

test("import picker cancel and error transitions keep file and preview consistent", async () => {
  const firstFile = { name: "a.json", content: "{}" };
  const report = {
    imported: ["a"],
    skipped: [],
    warnings: [],
    unsupported: [],
    auto_sync: { attempted: false, skippedReason: "preview", run: null, error: null, errorCode: null },
  };
  const previewed = reduceImportSelection(EMPTY_IMPORT_SELECTION, { type: "preview-start", file: firstFile });
  assert.deepEqual(previewed, { file: firstFile, report: null, confirmed: false });
  const ready = reduceImportSelection(previewed, { type: "preview-success", report });
  assert.deepEqual(ready, { file: firstFile, report, confirmed: false });
  // Cancelling the native dialog dispatches no reducer action: the existing
  // file, report and confirmation state object is preserved unchanged.
  const afterCancel = ready;
  assert.deepEqual(afterCancel, { file: firstFile, report, confirmed: false });

  // A failed native pick/read resets file and report together (no stale stats).
  const afterError = reduceImportSelection(ready, { type: "reset" });
  assert.deepEqual(afterError, { file: null, report: null, confirmed: false });

  // A new pick replaces the previous preview; a failed preview keeps only the
  // newly chosen file and disables Confirm until a report exists.
  const secondFile = { name: "b.json", content: "{" };
  const restarted = reduceImportSelection(ready, { type: "preview-start", file: secondFile });
  assert.deepEqual(restarted, { file: secondFile, report: null, confirmed: false });
  const failedPreview = reduceImportSelection(restarted, { type: "preview-failed" });
  assert.deepEqual(failedPreview, { file: secondFile, report: null, confirmed: false });
  const confirmedSelection = reduceImportSelection(ready, { type: "confirmed", report });
  assert.equal(confirmedSelection.confirmed, true);
  assert.deepEqual(confirmedSelection.file, firstFile);

  const importer = await source("ImportPanel");
  const chooseStart = importer.indexOf("const chooseFile = async");
  const chooseEnd = importer.indexOf("const confirm = async", chooseStart);
  const chooseBody = importer.slice(chooseStart, chooseEnd);
  const nativeCall = chooseBody.indexOf('tauriInvoke("import_pick_file")');
  const beforeDialog = chooseBody.slice(0, nativeCall);
  for (const sideEffect of ["dispatchSelection(", "setError(", "setFile(", "setReport(", "setConfirmed("]) {
    assert.equal(beforeDialog.includes(sideEffect), false,
      `opening the native dialog must not clear existing preview state (${sideEffect})`);
  }
  const cancelStart = chooseBody.indexOf("if (!picked) {");
  const cancelEnd = chooseBody.indexOf("}", cancelStart);
  const cancelBranch = chooseBody.slice(cancelStart, cancelEnd);
  assert.ok(cancelBranch.includes("setBusy(null);") && cancelBranch.includes("return;"));
  for (const sideEffect of ["dispatchSelection", "setError", "setFile", "setReport", "setConfirmed"]) {
    assert.equal(cancelBranch.includes(sideEffect), false,
      `cancelling the native dialog must be side-effect free (${sideEffect})`);
  }
  const catchStart = chooseBody.indexOf("} catch (reason)");
  const catchBody = chooseBody.slice(catchStart);
  assert.ok(catchBody.includes('dispatchSelection({ type: "reset" })'),
    "a native picker error clears file and report together");
  assert.ok(catchBody.includes("pickedImportErrorMessage(reason, lang)"),
    "native picker errors are mapped to localized copy");
  assert.ok(importer.includes('dispatchSelection({ type: "preview-start", file: { name, content } })'),
    "accepted files replace the previous selection/report together");
});

test("C11: Settings uses a two-level navigation with Language first and no sticky pill nav", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.equal(app.includes("SETTINGS_SECTIONS"), false, "the old in-page anchor list is gone");
  assert.equal(app.includes("page-section-nav"), false, "the sticky pill anchor nav is removed (M-13)");
  assert.ok(app.includes("<PageHeader title={i18n.t(\"settings.title\")} titleId=\"settings-title\" />"));
  assert.equal((app.match(/id="settings-title"/g) || []).length, 0, "the title id lives in PageHeader");
  assert.ok(app.includes('onUninstalled={invalidateAliasData}'));

  const settings = await source("SettingsPanel");
  for (const fragment of [
    "const SETTINGS_NAV", "const [section, setSection] = useState<SettingsSection>(\"general\");",
    'className="settings-layout"', 'className="settings-nav"', 'aria-label={t("settings.navAria")}',
    "settings.navGeneral", "settings.navShell", "settings.navData", "settings.navAdvanced", "settings.navDanger",
    "aria-current={section === item.id ? \"page\" : undefined}",
    'data-settings-section="general"', 'data-settings-section="shell"', 'data-settings-section="data"',
    'data-settings-section="advanced"', 'data-settings-section="danger"',
    'id="settings-general-title"', 'id="settings-data-title"', 'id="settings-advanced-title"',
    "t(\"settings.languageImmediate\")", 'name="language"',
    "ShellSettingsPanel", "UninstallPanel", "onUninstalled",
    "settings.dataImportAction", "settings.dataExportAction", "onOpenImport", "onOpenExport",
    "settings.configFolder", "settings.copyPath", "settings.howToChangeConfig",
    'className="settings-save-bar"', "settings.stickyBarAria", "settings.unsaved",
    "settings.otherChangesHint", "requestCancel", "requestReload", "settings.save",
    "focusShellsToken > 0", 'setSection("shell")',
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  // Language is the first control in General, before default shell and switches.
  const general = settings.slice(settings.indexOf('data-settings-section="general"'), settings.indexOf('data-settings-section="shell"'));
  assert.ok(general.indexOf('name="language"') < general.indexOf('name="default-shell"'));
  assert.ok(general.indexOf('name="default-shell"') < general.indexOf('name="allow-relative-paths"'));
  // M-24: backup/log retention settings live on Data & backup, not General.
  assert.equal(general.includes('name="backup-keep"'), false);
  assert.equal(general.includes('name="log-keep"'), false);
  const dataSection = settings.slice(settings.indexOf('data-settings-section="data"'), settings.indexOf('data-settings-section="advanced"'));
  assert.ok(dataSection.indexOf('name="backup-keep"') > 0 && dataSection.indexOf('name="log-keep"') > dataSection.indexOf('name="backup-keep"'));
  // M-23: save errors shown on other tabs carry the General scope prefix.
  assert.ok(settings.includes("settings.saveErrorScope"));
  assert.ok(settings.includes('data-testid="settings-save-error"'));
  assert.ok(settings.includes('section === "general"'));
  assert.equal(t("en", "settings.saveErrorScope", { error: "x" }), "General settings: x");
  assert.equal(t("zh", "settings.saveErrorScope", { error: "x" }), "通用设置：x");
  assert.equal(settings.includes("<h1"), false, "SettingsPanel must not duplicate the page h1");
  const shellPanel = await source("ShellSettingsPanel");
  assert.ok(shellPanel.includes('<h2 id="shell-settings-title"'));
  assert.ok(shellPanel.includes("tabIndex={-1}"));
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes('<h2 id="uninstall-title" tabIndex={-1}>'));
  const css = await stylesText();
  assert.equal(css.includes(".page-section-nav {"), false, "the sticky anchor pill style is removed");
  const layout = ruleBody(css, ".settings-layout {");
  assert.match(layout, /grid-template-columns:\s*220px minmax\(0, 760px\);/);
  // M-18: the save bar is an in-flow footer row; the sections above scroll,
  // so it never overlays the last form row at the default window size.
  const bar = ruleBody(css, ".settings-save-bar {");
  assert.match(bar, /position:\s*static;/);
  assert.match(bar, /flex:\s*0 0 auto;/);
  assert.equal(/position:\s*sticky/.test(bar), false, "the save bar must not overlay content");
  assert.equal(bar.includes("bottom: 0"), false);
  assert.match(bar, /background:\s*var\(--surface-raised\);/);
  assert.match(ruleBody(css, ".settings-sections {"), /overflow-y:\s*auto;/);
  assert.match(ruleBody(css, ".settings-sections {"), /flex:\s*1 1 auto;/);
  assert.match(ruleBody(css, ".settings-sections {"), /min-height:\s*0;/);
  assert.match(ruleBody(css, ".settings-content {"), /min-height:\s*0;/);
  assert.match(ruleBody(css, ".settings-save-bar {"), /margin-top:\s*var\(--space-4\);/);
  assert.match(ruleBody(css, ".settings-nav {"), /position:\s*sticky;/);
});

test("C10: Enter submits from plain wizard inputs only", () => {
  const input = (type = "text", inEditor = false) => ({ tagName: "INPUT", type, inEditor });
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input() }), true);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("search") }), true);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("email") }), true);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("password") }), true);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("number") }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("checkbox") }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("radio") }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("file") }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: input("text", true) }), false,
    "row editors, tag input and preview blocks own Enter");
  assert.equal(wizardEnterSubmits({ key: "Enter", target: { tagName: "TEXTAREA", type: "" } }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: { tagName: "SELECT", type: "" } }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: { tagName: "BUTTON", type: "button" } }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: null }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", shiftKey: true, target: input() }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", defaultPrevented: true, target: input() }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", isComposing: true, target: input() }), false);
  assert.equal(wizardEnterSubmits({ key: "a", target: input() }), false);
  assert.equal(wizardEnterSubmits({ key: "Escape", target: input() }), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", target: { tagName: "INPUT" } }), true,
    "missing type defaults to a plain text input");
});

test("C10: wizard fields live in a form whose Enter submit respects inner editors", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    '<form',
    'className="alias-wizard-form"',
    "noValidate",
    "onSubmit={(event) => {",
    "event.preventDefault();",
    "void save();",
    "onKeyDown={handleFormKeyDown}",
    "const handleFormKeyDown = (event: KeyboardEvent<HTMLFormElement>)",
    "wizardEnterSubmits({",
    'target?.closest(".row-editor, .tag-input, .preview-block")',
    "isComposing: event.nativeEvent.isComposing",
    "const savingRef = useRef(false);",
    "if (saving || savingRef.current) return;",
    "savingRef.current = true;",
    "savingRef.current = false;",
    "onRequestClose={handleRequestClose}",
    "initialFocusRef={nameRef}",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  assert.match(wizard, /onClick=\{save\} disabled=\{saving\} aria-busy=\{saving\}/);
  const saveStart = wizard.indexOf("const save = async");
  assert.ok(saveStart > 0 && wizard.indexOf("if (saving || savingRef.current) return;", saveStart) < wizard.indexOf("const finalized", saveStart),
    "a save already in flight must not run twice");
  assert.ok(
    wizard.indexOf("savingRef.current = true;", saveStart) < wizard.indexOf("await onSave(finalized)", saveStart),
    "the in-flight lock must be held synchronously before awaiting the save",
  );
  const wizardLf = wizard.split(String.fromCharCode(13)).join("");
  assert.ok(
    wizard.indexOf("savingRef.current = false;", saveStart) > wizard.indexOf("await onSave(finalized)", saveStart)
      && wizardLf.includes("} finally {" + String.fromCharCode(10) + "      savingRef.current = false;" + String.fromCharCode(10) + "      setSaving(false);"),
    "the in-flight lock resets even when the save settles with an error",
  );
  const formStart = wizard.indexOf("<form");
  const formEnd = wizard.indexOf("</form>", formStart);
  assert.ok(formStart > 0 && formEnd > formStart);
  const formSource = wizard.slice(formStart, formEnd);
  const buttons = [...formSource.matchAll(/<button\b([^>]*)>/g)].map((match) => match[1]);
  assert.ok(buttons.length >= 10, "the wizard form should still expose its controls");
  for (const attrs of buttons) {
    assert.match(attrs, /type="button"/, `form buttons must not implicitly submit: ${attrs.slice(0, 60)}`);
  }
});
test("IME composition guards Enter/Escape shortcuts and delete cancel", () => {
  assert.equal(isImeComposing({ isComposing: true }), true);
  assert.equal(isImeComposing({ keyCode: 229 }), true);
  assert.equal(isImeComposing({ nativeEvent: { isComposing: true } }), true);
  assert.equal(isImeComposing({ nativeEvent: { keyCode: 229 } }), true);
  assert.equal(isImeComposing({ isComposing: false, keyCode: 13 }), false);
  assert.equal(isImeComposing({}), false);
  assert.equal(isImeComposing(null), false);
  assert.equal(isImeComposing(undefined), false);
  assert.equal(wizardEnterSubmits({ key: "Enter", keyCode: 229, target: { tagName: "INPUT", type: "text" } }), false,
    "keyCode 229 without isComposing must not submit");
  assert.equal(wizardEnterSubmits({ key: "Enter", keyCode: 13, target: { tagName: "INPUT", type: "text" } }), true);
  const base = { key: "Escape", inPendingActions: true, hidden: false };
  assert.equal(shouldCancelDeleteConfirm(base), true);
  assert.equal(shouldCancelDeleteConfirm({ ...base, isComposing: true }), false);
  assert.equal(shouldCancelDeleteConfirm({ ...base, keyCode: 229 }), false);
  assert.equal(shouldCancelDeleteConfirm({ ...base, keyCode: 27 }), true);
});

test("IME composition is ignored by element-level Enter/Escape handlers", async () => {
  const tagInput = await source("TagInput");
  assert.ok(tagInput.includes("if (isImeComposing(event)) return;"));
  assert.ok(tagInput.includes("if (event.key === \"Enter\" || event.key === \",\")"));
  const wizard = await source("AliasWizard");
  assert.ok(wizard.includes("isImeComposing"));
  assert.ok((wizard.match(/if \(isImeComposing\(event\)\) return;/g) || []).length >= 2,
    "form Enter and restriction-path Enter both ignore IME composition");
  assert.ok(wizard.includes("keyCode: event.keyCode"));
  const modal = await source("Modal");
  assert.ok(modal.includes("if (isImeComposing(event)) return;"),
    "the shared modal ignores IME composition for Escape/Tab");
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes("isImeComposing(event)"));
  const table = await source("AliasTable");
  assert.equal(table.includes("isImeComposing"), false, "inline delete arming and its Escape handler are gone");
});
test("heading focus targets suppress the block-wide ring but keep control rings", async () => {
  const css = await stylesText();
  assert.match(css, /h1\[tabindex="-1"\]:focus-visible,\s*h2\[tabindex="-1"\]:focus-visible,\s*h3\[tabindex="-1"\]:focus-visible[^{]*\{\s*outline: none;\s*\}/);
  assert.match(css, /:where\(button, input, select, textarea, summary, a, \[tabindex\]\):focus-visible \{\s*outline: 3px solid var\(--focus-ring\);\s*outline-offset: 2px;\s*\}/);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.ok(app.includes('<PageHeader title={i18n.t("settings.title")} titleId="settings-title" />'));
  assert.ok(app.includes('<PageHeader title={i18n.t("sync.title")} subtitle={i18n.t("sync.subtitle")} />'));
  const header = await source("PageHeader");
  assert.ok(header.includes('<h1 id={titleId} className="page-title" tabIndex={-1} ref={titleRef}>{title}</h1>'));
});

test("wizard target-type hint is concise and the full explanation moved into an info popover", async () => {
  const wizard = await source("AliasWizard");
  const typeStart = wizard.indexOf('<label className="field-label" htmlFor="alias-target-type">');
  const targetStart = wizard.indexOf('<div className="field field-full">', typeStart);
  assert.ok(typeStart > 0 && targetStart > typeStart);
  const typeBlock = wizard.slice(typeStart, targetStart);
  assert.ok(typeBlock.includes('aria-describedby={fieldErrors.target_type ? "alias-target-type-error alias-target-type-hint" : "alias-target-type-hint"}'));
  assert.ok(typeBlock.includes('id="alias-target-type-hint"'));
  assert.ok(typeBlock.includes('t("wizard.targetTypeShortHint")'), "the visible helper stays one short line");
  assert.ok(typeBlock.includes("<InfoTip") && typeBlock.includes("text={targetTypeHint}"),
    "the long target-type explanation lives in an info popover beside the field");
  assert.ok(wizard.includes('const targetTypeHint = targetTypeExplanation(language);'));
  assert.equal(wizard.includes("targetTypeHint}</p>"), false, "the long paragraph is no longer printed inline");
  // The argv debug preview moved into the collapsed Advanced section.
  const advancedIndex = wizard.indexOf('id="alias-wizard-advanced"');
  const argvIndex = wizard.indexOf('data-testid="argv-preview"');
  assert.ok(advancedIndex > 0 && argvIndex > advancedIndex, "argv preview lives inside Advanced");
});
test("refresh and search announce distinct status copy", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "const lastFilters = useRef({ query, fuzzy, selectedTags });",
    "lastFilters.current.query !== query",
    "lastFilters.current.fuzzy !== fuzzy",
    "lastFilters.current.selectedTags !== selectedTags",
    "lastFilters.current = { query, fuzzy, selectedTags };",
    'loadingReason === "search" ? "aliases.searching" : "aliases.refreshing"',
    "setLoadingReason(null);",
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  assert.equal(app.includes('{searching ? t("aliases.searching") : ""}'), false,
    "refreshes must not be announced as searches");
});

test("GeneratedFilePanel keeps copy failures next to the trigger", async () => {
  const generated = await source("GeneratedFilePanel");
  for (const fragment of [
    "const [copyError, setCopyError] = useState<LocalizedMessage | null>(null);",
    'setCopyError(localized((_lang, translate) => translate("generated.copyFailed", { label: label(), error: String(reason) })));',
    "copiedKey === key && copyError",
    'className="form-error" role="alert">{copyError.render(language, t)}',
    "copiedKey === key && copied",
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }
  const copyStart = generated.indexOf("const copy = async");
  const copyEnd = generated.indexOf("const copyFeedback", copyStart);
  assert.ok(copyStart > 0 && copyEnd > copyStart);
  const copyBody = generated.slice(copyStart, copyEnd);
  assert.ok(copyBody.includes('setCopyError(localized((_lang, translate) => translate("generated.copyFailed", { label: label()'));
  assert.equal(copyBody.includes("setError(String(reason))"), false,
    "copy errors must not travel to the panel-top error region");
  assert.ok(generated.indexOf("const copyFeedback = (key: string)") >= copyEnd && copyEnd > 0);
  // Other failures still use the panel-level error state.
  assert.ok(generated.includes("setError("));
});

// ── tier A accessibility polish (R1–R10) ──────────────────────────

test("R1: shell settings panel only starts loading when no initial statuses arrived", async () => {
  const panel = await source("ShellSettingsPanel");
  assert.ok(panel.includes("const [loading, setLoading] = useState(initialStatuses.length === 0);"),
    "a non-empty initialStatuses snapshot must not leave Rescan stuck on Scanning…");
  assert.equal(panel.includes("const [loading, setLoading] = useState(true);"), false,
    "loading must derive from the initial snapshot, not an unconditional true");
  for (const fragment of [
    "const lastAdoptedStatuses = useRef<ShellStatus[] | null>(",
    "initialStatuses.length > 0 ? initialStatuses : null",
    "initialStatuses === lastAdoptedStatuses.current",
    "editing !== null || busy !== null",
    "disabled={loading || busy !== null}",
    "{loading ? t(\"shellSetup.scanning\") : t(\"shellSetup.rescan\")}",
    "if (active && statuses.length === 0)",
    "void load();",
    "setLoading(false);",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
});

test("R4: uninstall loader rows and the status summary localize raw shell ids", async () => {
  assert.equal(uninstallLoaderShellsText(["powershell5", "powershell7"], "en"), "PowerShell 5.1, PowerShell 7");
  assert.equal(uninstallLoaderShellsText(["powershell5", "powershell7"], "zh"), "PowerShell 5.1, PowerShell 7");
  assert.equal(uninstallLoaderShellsText(["bash", "zsh"], "en"), "Bash, Zsh");
  assert.equal(uninstallLoaderShellsText([], "en"), "");
  assert.equal(uninstallLoaderShellsText(["powershell5"]), "PowerShell 5.1", "default language is English");
  assert.equal(statusSummaryText({ version: "0.1.0", detected_shell: "powershell5", detection_source: "shell_env", config_directory: "/tmp" }, false, "zh"), "v0.1.0 · PowerShell 5.1");
  assert.equal(statusSummaryText({ version: "0.1.0", detected_shell: "bash", detection_source: "shell_env", config_directory: "/tmp" }, false, "en"), "v0.1.0 · Bash");
  assert.equal(statusSummaryText({ version: "0.1.0", detected_shell: null, detection_source: "installed", config_directory: "/tmp" }, false, "zh"), "v0.1.0 · 未检测到 Shell");
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes("uninstallLoaderShellsText(loader.shells, language)"));
  assert.equal(uninstall.includes("loader.shells.join"), false, "raw backend shell ids must not reach the uninstall preview");
  const lib = await readFile(new URL("./lib.ts", import.meta.url), "utf8");
  assert.ok(lib.includes('status.detected_shell ? shellLabel(status.detected_shell, language) : t(language, "status.noShell")'));
});

test("R8: captured_at UTC timestamps are localized for display but stay raw in metadata", async () => {
  assert.equal(formatCapturedAt("2026-01-01 05:06:07", "en", "UTC"), "Jan 1, 2026, 5:06 AM");
  assert.equal(formatCapturedAt("2026-01-01 05:06:07", "en", "Asia/Shanghai"), "Jan 1, 2026, 1:06 PM");
  assert.equal(formatCapturedAt("2026-01-01 05:06:07", "zh", "Asia/Shanghai"), "2026年1月1日 13:06");
  assert.equal(formatCapturedAt("2026-01-01 05:06:07", "zh", "UTC"), "2026年1月1日 05:06");
  assert.equal(formatCapturedAt("2026-01-01T05:06:07", "en", "UTC"), "Jan 1, 2026, 5:06 AM");
  assert.equal(formatCapturedAt("2026-01-01 05:06:07.250", "en", "UTC"), "Jan 1, 2026, 5:06 AM");
  assert.equal(formatCapturedAt("2026-12-31 23:59:59", "en", "Asia/Shanghai"), "Jan 1, 2027, 7:59 AM");
  assert.equal(formatCapturedAt("not a date", "en", "UTC"), "not a date");
  assert.equal(formatCapturedAt("2026-02-30 05:06:07", "en", "UTC"), "2026-02-30 05:06:07");
  assert.equal(formatCapturedAt("2026-01-01 25:06:07", "en", "UTC"), "2026-01-01 25:06:07");
  assert.equal(formatCapturedAt(null, "en", "UTC"), "");
  assert.equal(formatCapturedAt("", "zh", "UTC"), "");
  assert.equal(formatCapturedAt("2026-01-01 05:06:07", "en", "Not/AZone"), "2026-01-01 05:06:07");
  const doctor = await source("DoctorPanel");
  assert.ok(doctor.includes("formatCapturedAt(entry.captured_at, language)"));
  assert.ok(doctor.includes('t("doctor.captured", {'));
  const raw = overrideMetadataText({
    name: "old", shell: "bash", definition_kind: "function", recoverable: true, captured_at: "2026-01-01 05:06:07",
  }, "en");
  assert.match(raw, /captured_at: 2026-01-01 05:06:07/,
    "copied metadata keeps the raw backend timestamp");
});

test("R2: field boundaries and drawer hover copy meet WCAG contrast", async () => {
  const css = await stylesText();
  const rootEnd = css.indexOf("}", css.indexOf(":root {")) + 1;
  const root = css.slice(0, rootEnd);
  const token = (name: string) => {
    const match = root.split(`--${name}:`)[1]?.match(/^\s*(#[0-9a-fA-F]{3,8});/);
    assert.ok(match, `missing token --${name}`);
    return match[1];
  };
  const luminance = (hex: string) => {
    const value = hex.replace("#", "");
    const full = value.length === 3 ? value.split("").map((char) => char + char).join("") : value;
    const channels = [0, 2, 4]
      .map((offset) => parseInt(full.slice(offset, offset + 2), 16) / 255)
      .map((channel) => (channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4));
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
  };
  const contrast = (one: string, two: string) => {
    const a = luminance(one);
    const b = luminance(two);
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  };
  assert.notEqual(token("border-field"), token("border-control"),
    "field boundaries need a stronger token than decorative borders");
  for (const surface of ["surface-raised", "surface-page", "surface-control", "surface-alt"]) {
    assert.ok(contrast(token("border-field"), token(surface)) >= 3,
      `--border-field on --${surface} must reach 3:1`);
  }
  assert.match(ruleBody(css, "input, select, textarea {"), /border:\s*1px solid var\(--border-field\);/);
  assert.match(ruleBody(css, ".btn-secondary {"), /border:\s*1px solid var\(--border-field\);/);
  assert.ok(contrast(token("text-muted"), token("surface-page")) >= 4.5,
    "--text-muted must reach 4.5:1 on the page surface");
  assert.ok(contrast(token("text-hint"), token("surface-chip")) >= 4.5,
    "hint copy on chips must reach 4.5:1");
  assert.ok(contrast(token("border-control"), token("surface-raised")) >= 3,
    "default control borders must reach 3:1");
  assert.match(css, /\.btn-secondary:hover:not\(:disabled\):not\(\[aria-disabled="true"\]\) \{ color:\s*var\(--accent-strong\);/,
    "hover text uses the darker accent for 4.5:1 contrast");
});

test("R3: uninstall review guidance only uses an alert when the plan is blocked", async () => {
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes("{impact && !impact.canApply && ("));
  assert.ok(uninstall.includes('<p className="form-error" role="alert">{t("uninstall.blockedConfirm")}</p>'));
  for (const fragment of [
    "<Modal", 'labelledBy="uninstall-dialog-title"', "uninstall.retainSummary", "uninstall.purgeSummary",
    "uninstall.purgeCheck", 'name="uninstall-purge-acknowledge"', "className=\"technical-details\"",
    "uninstall.doneTitle", "uninstallOutcomeText(purge, language)", "uninstall.dangerTitle", "uninstall.dangerHint",
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }
  assert.equal(uninstall.includes("uninstall.confirmPurgeHint"), false, "the old inline confirmation hint is gone");
  assert.equal(uninstall.includes("uninstall.confirmUninstallHint"), false);
});

test("R5: settings load failure is announced and offers a focused retry", async () => {
  const settings = await source("SettingsPanel");
  assert.match(settings, /<p ref=\{loadErrorRef\} className="form-error" role="alert">\{t\("settings\.loadError", \{ error: loadFailure\?\.message \?\? error \}\)\}<\/p>/);
  assert.ok(settings.includes('<p role="status">{t("common.loading")}</p>'));
  assert.ok(settings.includes('aria-label={t("settings.retryAria")}'));
  assert.ok(settings.includes('aria-busy={retryingLoad || undefined}'));
  assert.ok(settings.includes('onClick={() => void retryLoad()}'));
  assert.match(settings, />\s*\{t\("settings\.retry"\)\}\s*<\/button>/);
  assert.equal(settings.includes('<p>{error ? t("settings.loadError", { error }) : t("common.loading")}</p>'), false,
    "the loading/error states must carry live region roles");
  const retryStart = settings.indexOf('t("settings.retry")');
  assert.ok(settings.lastIndexOf("<button", retryStart) > settings.indexOf("if (!draft)"),
    "the retry control only lives in the failed-load branch");
  for (const fragment of [
    "const retryButtonRef = useRef<HTMLButtonElement | null>(null);",
    "const loadErrorRef = useRef<HTMLParagraphElement | null>(null);",
    "const retryFocusTargetRef = useRef<\"title\" | \"retry\" | null>(null);",
    "const retryLoad = async () => {",
    "if (retryFocusToken === 0) return;",
    'document.getElementById("settings-title")?.focus();',
    "(retryButtonRef.current ?? loadErrorRef.current)?.focus();",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel retry focus is missing ${fragment}`);
  }
  assert.ok(settings.indexOf('if (retryingLoadRef.current) return;') < settings.indexOf('tauriInvoke("config_get")', settings.indexOf("const retryLoad")),
    "retry guards against re-entry before issuing the request");
});

test("R6: alias names stay row headers while the name cell opens the details sheet", async () => {
  const table = await source("AliasTable");
  assert.ok(table.includes('<th scope="row" className="cell-name">'));
  assert.ok(table.includes('className="alias-name-button"'));
  assert.ok(table.includes('title={alias.name}'));
  assert.equal(table.includes('<td className="cell-name">{alias.name}</td>'), false,
    "the alias name cell must be a row header");
  assert.equal((table.match(/scope="col"/g) || []).length, 5, "five column headers keep their scope");
  const css = await stylesText();
  const cellName = ruleBody(css, ".alias-table .cell-name {");
  assert.match(cellName, /font-weight:\s*600;/);
  assert.match(cellName, /color:\s*var\(--text\);/);
  assert.match(ruleBody(css, ".alias-table thead th {"), /text-transform:\s*none;/);
});

test("R7: Escape dismisses the settings discard confirmation and returns focus", async () => {
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "isImeComposing",
    "onKeyDown={(event) => {",
    "if (!pendingDiscard || busy) return;",
    'if (event.key !== "Escape" || event.defaultPrevented || isImeComposing(event)) return;',
    `if (event.target instanceof Element && event.target.closest('[role="dialog"][aria-modal="true"]')) return;`,
    "event.preventDefault();",
    "returnFocusRef.current = pendingDiscard;",
    "setPendingDiscard(null);",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  const handler = settings.indexOf("onKeyDown={(event) => {");
  assert.ok(handler > settings.indexOf("if (!draft)"), "the Escape handler lives on the draft editor, not the load branch");
  const guard = settings.indexOf('if (event.key !== "Escape"');
  const modalGuard = settings.indexOf("event.target instanceof Element", guard);
  const prevent = settings.indexOf("event.preventDefault();", guard);
  const close = settings.indexOf("setPendingDiscard(null);", guard);
  assert.ok(modalGuard > guard && prevent > modalGuard && close > prevent,
    "an open modal dialog owns Escape before the background discard confirmation closes");
});

test("R9: async previews, results and rescans announce completion", async () => {
  const generated = await source("GeneratedFilePanel");
  for (const fragment of [
    'className="visually-hidden" role="status"',
    'data-testid="generated-preview-status"',
    'data-testid="generated-preview-status-alt"',
    'data-testid="generated-reload-status"',
    'data-testid="generated-reload-status-alt"',
    "const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);",
    "const [reloadAnnouncement, setReloadAnnouncement] = useState<StatusAnnouncement | null>(null);",
    'nextStatusAnnouncement(previewSlot.current, latest.t("generated.previewReady"))',
    '{reloadAnnouncement?.slot === 0 ? reloadAnnouncement.text : ""}',
    '{reloadAnnouncement?.slot === 1 ? reloadAnnouncement.text : ""}',
    "setPreviewAnnouncement(null);",
    "setReloadAnnouncement(null);",
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }
  assert.equal(generated.includes('{preview ? t("generated.previewReady") : ""}'), false,
    "announcements must not derive from the preview body, so repeats stay silent");
  assert.ok(generated.includes('<div className="sync-results">'),
    "sync results keep their list structure");
  assert.equal(generated.includes('className="sync-results" aria-live="polite"'), false,
    "the result list is not a live region wrapping its buttons and alerts");
  assert.ok(generated.includes('role="status"') && generated.includes("{syncMessage.render(language, t)}"),
    "the pure sync summary remains the status announcement");
  assert.ok(generated.includes('className={syncRun?.failed ? "form-error" : "sync-status-line"} role="status"'),
    "the sync summary is a single status line, not a wrapper around the results");
  assert.ok(generated.includes('<details className="sync-error-detail">'),
    "sync error details keep their plain disclosure structure");
  const generatedStart = generated.indexOf("useEffect(() => {");
  const generatedLanguage = generated.slice(generatedStart, generated.indexOf("[language]", generatedStart));
  assert.ok(generatedLanguage.includes("setPreviewAnnouncement(null);")
    && generatedLanguage.includes("setReloadAnnouncement(null);"),
    "a language switch clears resolved announcements instead of replaying them");

  const panel = await source("ShellSettingsPanel");
  for (const fragment of [
    "const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);",
    "const [resultAnnouncement, setResultAnnouncement] = useState<StatusAnnouncement | null>(null);",
    'data-testid="shell-preview-status"',
    'data-testid="shell-preview-status-alt"',
    'data-testid="shell-result-status"',
    'data-testid="shell-result-status-alt"',
    'latest.t("shellSetup.shellPreviewReady", { shell: shellLabel(shell, latest.language()) })',
    'latest.t("shellSetup.shellResultReady", { shell: shellLabel(shell, latest.language()) })',
    '{plan && previewAnnouncement?.slot === 0 ? previewAnnouncement.text : ""}',
    '{plan && previewAnnouncement?.slot === 1 ? previewAnnouncement.text : ""}',
    '{outcome && resultAnnouncement?.slot === 0 ? resultAnnouncement.text : ""}',
    '{outcome && resultAnnouncement?.slot === 1 ? resultAnnouncement.text : ""}',
    "setPreviewAnnouncement(null);",
    "setResultAnnouncement(null);",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  assert.equal(panel.includes("shell-preview-status-${status.shell}"), false,
    "announcements live in panel-level alternating regions, not per row");
  assert.equal((panel.match(/onBlur=\{\(\) => \{ setPlan\(null\); setPreviewAnnouncement\(null\); \}\}/g) || []).length, 2,
    "blurring a path field clears the preview announcement together with the plan");
  const replaceStart = panel.indexOf("const replaceStatuses =");
  const replaceBody = panel.slice(replaceStart, panel.indexOf("const disable =", replaceStart));
  assert.ok(replaceBody.includes("setPreviewAnnouncement(null);") && replaceBody.includes("setResultAnnouncement(null);"),
    "replaceStatuses clears both announcements together with plan/outcome");
  const previewStart = panel.indexOf("const preview = async");
  const previewBody = panel.slice(previewStart, panel.indexOf("const startEditing", previewStart));
  assert.ok(previewBody.indexOf("setPreviewAnnouncement(null);") < previewBody.indexOf('tauriInvoke("shell_setup_plan"'),
    "each preview clears the previous preview announcement before running");
  assert.ok(previewBody.indexOf("setResultAnnouncement(null);") > 0
    && previewBody.indexOf("setResultAnnouncement(null);") < previewBody.indexOf('tauriInvoke("shell_setup_plan"'),
    "each preview clears the stale result announcement with its outcome");
  const panelLanguageEnd = panel.indexOf("}, [language]);");
  assert.ok(panelLanguageEnd > 0, "ShellSettingsPanel must clear announcements on language change");
  const panelLanguageEffect = panel.slice(panel.lastIndexOf("useEffect", panelLanguageEnd), panelLanguageEnd);
  assert.ok(panelLanguageEffect.includes("setPreviewAnnouncement(null);")
    && panelLanguageEffect.includes("setResultAnnouncement(null);"),
    "language switches clear resolved shell panel announcements");
  const applyStart = panel.indexOf("const apply = async");
  const applyBody = panel.slice(applyStart, panel.indexOf("const openLoaderPlan", applyStart));
  assert.ok(applyBody.indexOf("setResultAnnouncement(null);") < applyBody.indexOf('tauriInvoke("shell_setup_apply"'),
    "each apply clears the previous result announcement before running");
  assert.ok(applyBody.indexOf("setOutcome(result);") < applyBody.indexOf("setResultAnnouncement(announcement.announcement);"));

  const wizard = await source("ShellSetupWizard");
  for (const fragment of [
    "const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);",
    "const [resultAnnouncement, setResultAnnouncement] = useState<StatusAnnouncement | null>(null);",
    'data-testid="shell-setup-preview-status"',
    'data-testid="shell-setup-preview-status-alt"',
    'data-testid="shell-setup-result-status"',
    'data-testid="shell-setup-result-status-alt"',
    'latest.t("shellSetup.wizardPreviewReady", { shells: shellCountLabel(next.length, latest.language()) })',
    'latest.t("shellSetup.wizardResultReady", { shells: shellCountLabel(results.length, latest.language()) })',
    '{plans.length > 0 && previewAnnouncement?.slot === 0 ? previewAnnouncement.text : ""}',
    '{plans.length > 0 && previewAnnouncement?.slot === 1 ? previewAnnouncement.text : ""}',
    '{outcomes.length > 0 && resultAnnouncement?.slot === 0 ? resultAnnouncement.text : ""}',
    '{outcomes.length > 0 && resultAnnouncement?.slot === 1 ? resultAnnouncement.text : ""}',
    "setPreviewAnnouncement(null);",
    "setResultAnnouncement(null);",
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }
  assert.equal(wizard.includes('aria-live="polite"'), false,
    "the wizard uses hidden role=status regions, not a loose live attribute");
  const wizardLanguageEnd = wizard.indexOf("}, [language]);");
  assert.ok(wizardLanguageEnd > 0, "ShellSetupWizard must clear announcements on language change");
  const wizardLanguageEffect = wizard.slice(wizard.lastIndexOf("useEffect", wizardLanguageEnd), wizardLanguageEnd);
  assert.ok(wizardLanguageEffect.includes("setPreviewAnnouncement(null);")
    && wizardLanguageEffect.includes("setResultAnnouncement(null);"),
    "language switches clear resolved wizard announcements");
  const wizardApplyStart = wizard.indexOf("const apply = async");
  const wizardApply = wizard.slice(wizardApplyStart, wizard.indexOf("const skip = async", wizardApplyStart));
  assert.ok(wizardApply.indexOf("setResultAnnouncement(null);") > 0
    && wizardApply.indexOf("setResultAnnouncement(null);") < wizardApply.indexOf('tauriInvoke("shell_setup_apply"'),
    "each wizard apply clears the previous result announcement before running");

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "const [rescanAnnouncement, setRescanAnnouncement] = useState<StatusAnnouncement | null>(null);",
    "setRescanAnnouncement(null);",
    "let findingCount: number | null = null;",
    "const announcement = nextStatusAnnouncement(",
    'data-testid="doctor-rescan-status"',
    'data-testid="doctor-rescan-status-alt"',
    '{rescanAnnouncement?.slot === 0 ? rescanAnnouncement.text : ""}',
    '{rescanAnnouncement?.slot === 1 ? rescanAnnouncement.text : ""}',
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }
  const rescanStart = doctor.indexOf("let cancelled = false;");
  assert.ok(rescanStart > 0);
  const rescanEffect = doctor.slice(rescanStart);
  assert.ok(rescanEffect.indexOf("setRescanAnnouncement(null);") < rescanEffect.indexOf('tauriInvoke("doctor_status")'),
    "each rescan clears the previous announcement before reloading");
  const doctorStart = doctor.indexOf("useEffect(() => {");
  const doctorLanguage = doctor.slice(doctorStart, doctor.indexOf("[language]", doctorStart));
  assert.ok(doctorLanguage.includes("setRescanAnnouncement(null);"),
    "a language switch clears the resolved rescan announcement");
});

test("R10: uninstall steps and the first-run wizard hand focus to the next context", async () => {
  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    "const reviewHeadingRef = useRef<HTMLHeadingElement | null>(null);",
    "const doneHeadingRef = useRef<HTMLHeadingElement | null>(null);",
    "const reviewButtonRef = useRef<HTMLButtonElement | null>(null);",
    'const previousStage = useRef<Stage>("idle");',
    "const previous = previousStage.current;",
    "previousStage.current = stage;",
    'if (stage === "reviewed") {',
    "reviewHeadingRef.current?.focus();",
    '} else if (stage === "done") {',
    "doneHeadingRef.current?.focus();",
    '} else if (previous !== "idle") {',
    "const active = document.activeElement;",
    "if (!active || active === document.body || !active.isConnected) {",
    "reviewButtonRef.current?.focus();",
    '<h3 ref={reviewHeadingRef} tabIndex={-1}>{t("uninstall.reviewTitle")}</h3>',
    '<h3 ref={doneHeadingRef} tabIndex={-1}>{t("uninstall.doneTitle")}</h3>',
    "ref={reviewButtonRef} onClick={() => void review()}",
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }
  const stageEffect = uninstall.slice(uninstall.indexOf("const previous = previousStage.current;"));
  assert.ok(stageEffect.indexOf('if (stage === "reviewed")') < stageEffect.indexOf("reviewHeadingRef.current?.focus()"));
  assert.ok(stageEffect.indexOf('} else if (stage === "done")') < stageEffect.indexOf("doneHeadingRef.current?.focus()"));
  assert.ok(stageEffect.indexOf('} else if (previous !== "idle")') < stageEffect.indexOf("const active = document.activeElement;"));
  assert.ok(stageEffect.indexOf("const active = document.activeElement;") < stageEffect.indexOf("reviewButtonRef.current?.focus()"),
    "returning to Review must only happen when the reset actually lost focus");

  const wizard = await source("ShellSetupWizard");
  for (const fragment of [
    "const titleRef = useRef<HTMLHeadingElement | null>(null);",
    "if (!firstRun) return;",
    "const active = document.activeElement;",
    "if (!active || active === document.body) titleRef.current?.focus();",
    '<h2 id="shell-setup-title" className="modal-title" ref={titleRef} tabIndex={-1}>',
    "initialFocusRef={firstRun ? titleRef : undefined}",
    "<Modal",
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "const focusAfterWizardClose = useRef(false);",
    "const closeShellWizard = () => {",
    "focusAfterWizardClose.current = true;",
    "onClose={closeShellWizard}",
    "if (showShellWizard || !focusAfterWizardClose.current) return;",
    "focusAfterWizardClose.current = false;",
    "const heading = pageAreaRef.current?.querySelector<HTMLElement>(`[data-page=\"${page}\"] h1`);",
    "heading?.focus();",
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  assert.equal(app.includes("onClose={() => { setShowShellWizard(false); void loadShellState(); }}"), false,
    "closing the wizard must go through the focus-restoring handler");
});

test("nextStatusAnnouncement alternates slots for repeated identical copy", () => {
  const first = nextStatusAnnouncement(0, "Ready.");
  assert.deepEqual(first, { announcement: { text: "Ready.", slot: 0 }, slot: 1 });
  const second = nextStatusAnnouncement(first.slot, "Ready.");
  assert.deepEqual(second, { announcement: { text: "Ready.", slot: 1 }, slot: 0 });
  assert.notEqual(first.announcement.slot, second.announcement.slot,
    "repeated identical copy must land in the other live region slot");
});

// ── tier B: async busy focus recovery (B1) ────────────────────────

test("B1: busy focus helpers return focus only when it was truly lost", async () => {
  const base = { stillBusy: false, connected: true, disabled: false, activeIsLost: true };
  assert.equal(shouldRestoreBusyFocus(base), true);
  assert.equal(shouldRestoreBusyFocus({ ...base, stillBusy: true }), false);
  assert.equal(shouldRestoreBusyFocus({ ...base, connected: false }), false);
  assert.equal(shouldRestoreBusyFocus({ ...base, disabled: true }), false);
  assert.equal(shouldRestoreBusyFocus({ ...base, activeIsLost: false }), false,
    "focus moved by the user must never be stolen");

  const body = { isConnected: true };
  const active = { isConnected: true };
  assert.equal(focusIsLost(null, body), true);
  assert.equal(focusIsLost(undefined, body), true);
  assert.equal(focusIsLost(body, body), true);
  assert.equal(focusIsLost({ isConnected: false }, body), true);
  assert.equal(focusIsLost(active, body), false);

  assert.equal(resolveBusyTrigger(null), null);
  assert.equal(resolveBusyTrigger(undefined), null);
  assert.equal(resolveBusyTrigger({ isConnected: true } as unknown as Element), null,
    "node has no DOM element type; helper falls back safely");
  assert.equal(activeBusyTrigger(), null, "node has no document; helper is a safe no-op");

  const hook = await readFile(new URL("./useBusyFocus.ts", import.meta.url), "utf8");
  for (const fragment of [
    "export function useBusyFocus(",
    "if (busy) return;",
    "pendingRef.current = null;",
    "focusIsLost(document.activeElement, document.body)",
    "shouldRestoreBusyFocus(",
    "target.focus();",
    "if (!lost) return;",
    "pending.fallback?.()",
    "if (fallback?.isConnected && !isUnavailable(fallback)) fallback.focus();",
    "aria-disabled",
    "element.hasAttribute(\"disabled\")",
  ]) {
    assert.ok(hook.includes(fragment), `useBusyFocus is missing ${fragment}`);
  }
});

test("B1: Settings save and GeneratedFilePanel actions restore lost busy focus", async () => {
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "const saveFocusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(busy, saveFocusRef);",
    "const save = async (trigger?: Element | null) => {",
    "saveFocusRef.current = { target: resolveBusyTrigger(trigger) ?? saveButtonRef.current };",
    "ref={saveButtonRef} className=\"btn-primary\" onClick={(event) => void save(event.currentTarget)} disabled={busy || languageSaving}",
    "disabled={busy}",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  assert.ok(
    settings.indexOf("saveFocusRef.current = { target: resolveBusyTrigger(trigger) ?? saveButtonRef.current };")
      < settings.indexOf("setBusy(true);"),
    "Settings must capture the Save trigger before the busy flag disables it",
  );

  const generated = await source("GeneratedFilePanel");
  for (const fragment of [
    "const focusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(busy !== null, focusRef);",
    "const run = async (command: RunKind, trigger?: Element | null) => {",
    "const runSync = async (trigger?: Element | null) => {",
    "focusRef.current = { target: resolveBusyTrigger(trigger) };",
    'onClick={(event) => void runSync(event.currentTarget)} disabled={busy !== null}',
    'onClick={(event) => void run("generated_preview", event.currentTarget)} disabled={busy !== null}',
    'onClick={(event) => void run("reload_command", event.currentTarget)}',
    "disabled={busy !== null}",
    "resolveBusyTrigger",
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }
  assert.equal((generated.match(/focusRef\.current = \{ target: resolveBusyTrigger\(trigger\) \};/g) ?? []).length, 2,
    "both preview/reload and sync actions remember their clicked trigger");
  const runPreview = generated.indexOf("const run = async");
  const runSync = generated.indexOf("const runSync = async");
  assert.ok(generated.indexOf("focusRef.current = { target: resolveBusyTrigger(trigger) };", runPreview)
    < generated.indexOf("setBusy(command);", runPreview), "run remembers focus before setBusy");
  assert.ok(generated.indexOf("focusRef.current = { target: resolveBusyTrigger(trigger) };", runSync)
    < generated.indexOf('setBusy("sync_aliases");', runSync), "runSync remembers focus before setBusy");
});

test("B1: ShellSettingsPanel restores row focus, rescan focus and the editor first field", async () => {
  const panel = await source("ShellSettingsPanel");
  for (const fragment of [
    "const actionFocusRef = useRef<BusyFocusRequest | null>(null);",
    "const rescanFocusRef = useRef<BusyFocusRequest | null>(null);",
    "const firstEditorInputRef = useRef<HTMLInputElement | null>(null);",
    "useBusyFocus(busy !== null, actionFocusRef);",
    "useBusyFocus(loading, rescanFocusRef);",
    "firstEditorInputRef.current?.focus();",
    "ref={isEditing ? firstEditorInputRef : undefined}",
    "rememberActionFocus(trigger ?? null, shell);",
    "const rowActionButton = (shell: string): HTMLButtonElement | null => {",
    "rescanFocusRef.current = { target: resolveBusyTrigger(event.currentTarget) };",
    "editorTriggerRef.current = trigger instanceof HTMLElement ? trigger : rowActionButton(status.shell);",
    "editorFocusRef.current = status.shell;",
    "setEditorFocusToken((value) => value + 1);",
    "returnEditorFocusRef.current = editorTriggerRef.current;",
    "disabled={loading || busy !== null}",
    "disabled={busy !== null}",
    "disabled={busy !== null || !plan || plan.shell !== status.shell}",
    "target: loaderOpenerRef.current && loaderOpenerRef.current.isConnected ? loaderOpenerRef.current : null,",
    "loaderOpenerRef.current = resolveBusyTrigger(trigger);",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  assert.equal(panel.includes("loaderOpenerRef.current = document.activeElement"), false,
    "loader opener must come from the clicked trigger, not document.activeElement");
  assert.ok(panel.indexOf("loaderOpenerRef.current = resolveBusyTrigger(trigger);") < panel.indexOf("setBusy(`loader-plan-${shell}`);"),
    "loader opener is recorded before the plan request disables the trigger");
  assert.ok(panel.indexOf("rememberActionFocus(trigger ?? null, shell);") < panel.indexOf("setBusy(`disable-${shell}`);"),
    "disable remembers focus before busy");
  assert.ok(panel.indexOf("rememberActionFocus(trigger ?? null, shell);") < panel.indexOf("setBusy(`preview-${shell}`);"),
    "preview remembers focus before busy");
  assert.ok(panel.indexOf("rememberActionFocus(trigger ?? null, shell);") < panel.indexOf("setBusy(`apply-${shell}`);"),
    "apply remembers focus before busy");
  assert.ok(panel.indexOf("setEditorFocusToken((value) => value + 1);") < panel.indexOf("setEditing(status.shell);"),
    "opening the editor queues the first-field focus before rendering it");
  const editorFocusStart = panel.indexOf("useEffect(() => {", panel.indexOf("useBusyFocus(loading, rescanFocusRef);"));
  const editorFocusEnd = panel.indexOf("}, [editorFocusToken]);", editorFocusStart);
  assert.ok(editorFocusStart > 0 && editorFocusEnd > editorFocusStart, "editor focus effect must exist");
  const editorFocusEffect = panel.slice(editorFocusStart, editorFocusEnd);
  assert.ok(editorFocusEffect.includes("firstEditorInputRef.current?.focus();"));
  assert.equal(editorFocusEffect.includes("focusIsLost"), false,
    "opening the editor is an explicit user action and must take focus from any prior control");

  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const previewFocusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(previewing, previewFocusRef);",
    "const runPreview = async (trigger?: Element | null) => {",
    "previewFocusRef.current = { target: resolveBusyTrigger(trigger) };",
    "onClick={(event) => void runPreview(event.currentTarget)} disabled={previewing}",
    "disabled={previewing}",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  assert.ok(wizard.indexOf("previewFocusRef.current = { target: resolveBusyTrigger(trigger) };") < wizard.indexOf("setPreviewing(true);"),
    "preview remembers the clicked trigger before setPreviewing");
});

test("B1: Import, Doctor and Uninstall busy actions keep a sensible focus landing", async () => {
  const importer = await source("ImportPanel");
  for (const fragment of [
    "const focusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(busy !== null, focusRef);",
    "fallback: () => summaryRef.current ?? errorRef.current ?? confirmButtonRef.current,",
    "target: resolveBusyTrigger(confirmButtonRef.current),",
    "fallback: () => summaryRef.current ?? errorRef.current,",
    '<Alert tone="danger" title={t("import.invalidTitle")}',
    "ref={errorRef} tabIndex={-1}",
    "ref={summaryRef} role=\"status\" className=\"import-summary\" tabIndex={-1}",
    "ref={confirmButtonRef}",
    "disabled={busy === \"confirm\"}",
    "disabled={!report || confirmed || busy !== null || !counts || counts.imported === 0}",
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel is missing ${fragment}`);
  }
  assert.ok(
    importer.indexOf("focusRef.current = {", importer.indexOf("const confirm = async"))
      < importer.indexOf('setBusy("confirm");', importer.indexOf("const confirm = async")),
    "confirm remembers focus before setBusy",
  );
  assert.ok(
    importer.indexOf("focusRef.current = {", importer.indexOf("const selectFile = async"))
      < importer.indexOf('setBusy("preview");', importer.indexOf("const selectFile = async")),
    "preview remembers the fallback before setBusy",
  );

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "const rescanFocusRef = useRef<BusyFocusRequest | null>(null);",
    "const overridesFocusRef = useRef<BusyFocusRequest | null>(null);",
    "const actionFocusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(loading, rescanFocusRef);",
    "useBusyFocus(overridesLoading, overridesFocusRef);",
    "useBusyFocus(actionBusy !== null, actionFocusRef);",
    "rescanFocusRef.current = {",
    "overridesFocusRef.current = {",
    "actionFocusRef.current = {",
    "fallback: () => actionErrorRef.current ?? actionNoticeRef.current ?? headingElement(),",
    "ref={actionNoticeRef} className=\"sync-status-line\" role=\"status\" tabIndex={-1}",
    "ref={actionErrorRef} className=\"form-error\" role=\"alert\" tabIndex={-1}",
    "disabled={loading}",
    "disabled={overridesLoading || loading}",
    "disabled={actionBusy !== null || loading}",
    "const runAction = useCallback(async (finding: DoctorFinding, index: number) => {",
    "onClick={() => void runAction(finding, index)}",
    "target: resolveBusyTrigger(event.currentTarget),",
    "setReloadToken((value) => value + 1)",
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }
  assert.equal(doctor.includes("runAction(finding, index, event.currentTarget)"), false,
    "runAction must not keep an unused trigger parameter");

  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    "const actionFocusRef = useRef<BusyFocusRequest | null>(null);",
    "useBusyFocus(busy, actionFocusRef);",
    "target: resolveBusyTrigger(reviewButtonRef.current),",
    "target: resolveBusyTrigger(confirmButtonRef.current),",
    "fallback: () => errorRef.current ?? confirmButtonRef.current,",
    "ref={errorRef} className=\"form-error\" role=\"alert\" tabIndex={-1}",
    "ref={confirmButtonRef}",
    "disabled={busy || !impact || !impact.canApply || (purge && !purgeAcknowledged)}",
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }
  const stageEffect = uninstall.indexOf("const previous = previousStage.current;");
  const busyHook = uninstall.indexOf("useBusyFocus(busy, actionFocusRef);");
  assert.ok(stageEffect > 0 && busyHook > stageEffect,
    "the busy focus hook runs after the stage handoff so headings win");
  assert.ok(uninstall.indexOf("target: resolveBusyTrigger(reviewButtonRef.current),") < uninstall.indexOf("setBusy(true);", uninstall.indexOf("const review = async")),
    "review remembers its trigger before setBusy");
  assert.ok(uninstall.indexOf("target: resolveBusyTrigger(confirmButtonRef.current),") < uninstall.indexOf("setBusy(true);", uninstall.indexOf("const confirm = async")),
    "confirm remembers its trigger before setBusy");
});

// ── tier B: contextual accessible names (B2) ──────────────────────

test("B2: shell settings, generated copy and doctor actions name their target", async () => {
  const panel = await source("ShellSettingsPanel");
  for (const fragment of [
    "<Switch", 'label={t("shellSetup.toggleAria", { shell: shellLabel(status.shell, language) })}',
    "<Menu", 'label={t("shellSetup.moreActionsAria", { shell: shellLabel(status.shell, language) })}',
    'label: t("shellSetup.update")',
    'label: status.loader_status === "installed"',
    '? t("shellSetup.repairLoader")', ': t("shellSetup.installLoader")',
    'label: t("shellSetup.removeLoader")',
    'aria-label={t("shellSetup.cancelEditorAria", { shell: shellLabel(status.shell, language) })}',
    'busy === `preview-${status.shell}` ? "shellSetup.previewEditorBusyAria" : "shellSetup.previewEditorAria"',
    'busy === `apply-${status.shell}` ? "shellSetup.applyEditorBusyAria" : "shellSetup.applyEditorAria"',
    "{ shell: shellLabel(status.shell, language) },",
    'aria-label={t("shellSetup.clearExecutableAria", { shell: shellLabel(status.shell, language) })}',
    'aria-label={t("shellSetup.clearProfileAria", { shell: shellLabel(status.shell, language) })}',
    'aria-label={loading ? t("shellSetup.scanning") : t("shellSetup.rescanShellAria")}',
    'shellSetup.loaderOk', 'shellSetup.loaderMissingBadge', 'shellSetup.loaderInvalidBadge', 'shellSetup.notDetectedBadge',
    '{t("common.cancel")}',
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  assert.equal(panel.includes("{t(\"shellSetup.enable\")}"), false,
    "the enable/disable text button is replaced by a switch");
  assert.equal(panel.includes("{t(\"shellSetup.disable\")}"), false);

  const generated = await source("GeneratedFilePanel");
  for (const fragment of [
    'aria-label={t("generated.copyPreviewAria")}',
    'aria-label={t("generated.copyReloadAria", { shell: shellLabel(shell, language) })}',
    'aria-label={t("generated.copySyncResultAria", { shell: shellLabel(result.shell, language) })}',
    '{t("common.copy")}',
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }
  assert.equal((generated.match(/\{t\("common\.copy"\)\}/g) ?? []).length, 3,
    "all three Copy buttons keep their visible label while gaining aria-labels");

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "const actionContext = `${finding.shell ? shellLabel(finding.shell, language) : t(\"doctor.global\")} — ${text.title}`;",
    'aria-label={t("doctor.copySuggestionAria", { index: index + 1, title: text.title })}',
    'aria-label={t("doctor.copyMetadataAria", { summary: overrideSummary(entry, language) })}',
    'aria-label={t("doctor.actionAria", {',
    'action: actionBusy === actionKey ? t("doctor.actionRunning") : doctorActionLabel(action, language),',
    "context: actionContext,",
    '{t("doctor.copySuggestion")}',
    '{t("doctor.copyMetadata")}',
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }

  const settings = await source("SettingsPanel");
  for (const fragment of [
    'aria-label={t("settings.cancelAria")}',
    '{t("common.cancel")}',
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    'aria-label={t("uninstall.cancelReviewAria")}',
    '{t("common.cancel")}',
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }
});

// ── tier C: accessibility polish (C1–C10) ────────────────────────

test("C1: localized errors and notices re-render on language switch instead of being dropped", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  assert.ok(aliasesStart > 0 && aliasesEnd > aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  for (const fragment of [
    "const [loadSucceeded, setLoadSucceeded] = useState(false);",
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    "const [syncAutoSync, setSyncAutoSync] = useState<AutoSync | null>(null);",
    "setLoadSucceeded(true);",
    "setLoadSucceeded(false);",
    't("aliases.loadError", { error: storageErrorMessage(reason, _lang).message })',
    "const syncNotice = syncAutoSync ? autoSyncNotice(syncAutoSync, language, syncOperation) : null;",
    "{error.render(language, t)}",
    "error || !loadSucceeded ? null : filtered ? (",
    "showRowError(localized((lang) => preflightMessage(result.preflight, lang)))",
    'showAutoSync(result.autoSync, "save");',
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage is missing ${fragment}`);
  }
  assert.equal(/useEffect\(\(\) => \{[^}]*\}, \[language\]\)/.test(aliases), false,
    "AliasesPage must not clear load/row errors or sync notices on a language switch");

  const panel = await source("ShellSettingsPanel");
  const panelLangEnd = panel.indexOf("}, [language]);");
  const panelLang = panel.slice(panel.lastIndexOf("useEffect", panelLangEnd), panelLangEnd);
  assert.ok(panelLang.includes("setPreviewAnnouncement(null);") && panelLang.includes("setResultAnnouncement(null);"));
  for (const fragment of ["setNotice(null);", "setError(null);", "setLoaderError(null);"]) {
    assert.equal(panelLang.includes(fragment), false, `ShellSettingsPanel language effect must not drop ${fragment}`);
  }
  for (const fragment of [
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    "const [notice, setNotice] = useState<LocalizedMessage | null>(null);",
    "const [loaderError, setLoaderError] = useState<LocalizedMessage | null>(null);",
    'setNotice(localized((_lang, t) => t("shellSetup.status.disabled")))',
    'setError(localized((_lang, t) => t("shellSetup.rescanFailed", { error: storageErrorMessage(reason, _lang).message })))',
    'showEditorError(localized((lang, t) => t("shellSetup.applyFailed", { error: setupErrorMessage(reason, lang) })))',
    'setNotice(localized((lang, t) => t("shellSetup.resultConfigSaved", { shell: shellLabel(shell, lang) })))',
    "shell-editor-error-${status.shell}",
    'setLoaderError(localized((lang, t) => t("shellSetup.loaderAction.applyFailed", {',
    "{notice.render(language, t)}",
    "{error.render(language, t)}",
    "error={loaderError ? loaderError.render(language, t) : null}",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  for (const kept of ["setPlan(", "setOutcome(", "setLoaderPlan(", "setLoaderOutcome("]) {
    assert.equal(panelLang.includes(kept), false,
      `structured data (${kept}) is not localized and must survive a language switch`);
  }

  const wizard = await source("ShellSetupWizard");
  const wizardLangEnd = wizard.indexOf("}, [language]);");
  const wizardLang = wizard.slice(wizard.lastIndexOf("useEffect", wizardLangEnd), wizardLangEnd);
  assert.ok(wizardLang.includes("setPreviewAnnouncement(null);") && wizardLang.includes("setResultAnnouncement(null);"));
  assert.equal(wizardLang.includes("setActionError(null);"), false,
    "ShellSetupWizard keeps action errors across language switches");
  for (const fragment of [
    "const [actionError, setActionError] = useState<LocalizedMessage | null>(null);",
    "const readinessMessage = (): LocalizedMessage => localized(",
    'setActionError(localized((lang, translate) => translate("shellSetup.applyFailed", { error: setupErrorMessage(reason, lang) })))',
    "{actionError.render(language, t)}",
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }

  const banner = await source("ShellStartupBanner");
  assert.equal(/useEffect\(\(\) => \{[^}]*setError/.test(banner), false,
    "ShellStartupBanner keeps its error across language switches");
  assert.equal(/useEffect\(\(\) => \{[^}]*setOutcomes/.test(banner), false,
    "structured outcomes survive a language switch");
  assert.ok(banner.includes("const [error, setError] = useState<LocalizedMessage | null>(null);"));
  assert.ok(banner.includes("{error.render(language, t)}"));

  const uninstall = await source("UninstallPanel");
  assert.equal(/useEffect\(\(\) => \{ setError\(null\); \}, \[language\]\)/.test(uninstall), false,
    "UninstallPanel keeps its localized error across language switches");
  assert.ok(uninstall.includes("const [error, setError] = useState<LocalizedMessage | null>(null);"));
  assert.ok(uninstall.includes("{error.render(language, t)}"));

  const importPanel = await source("ImportPanel");
  assert.equal(importPanel.includes("[language]"), false, "ImportPanel keeps its error; no language clear effect");
  assert.ok(importPanel.includes("const [error, setError] = useState<LocalizedMessage | null>(null);"));
  assert.ok(importPanel.includes("{error.render(language, t)}"));

  const generated = await source("GeneratedFilePanel");
  const generatedLangEnd = generated.indexOf("}, [language]);");
  const generatedLang = generated.slice(generated.lastIndexOf("useEffect", generatedLangEnd), generatedLangEnd);
  assert.ok(generatedLang.includes("setPreviewAnnouncement(null);") && generatedLang.includes("setReloadAnnouncement(null);"));
  for (const fragment of ["setError(null);", "setSyncMessage(null);", "setSyncError(null);"]) {
    assert.equal(generatedLang.includes(fragment), false, `GeneratedFilePanel language effect must not drop ${fragment}`);
  }
  for (const fragment of [
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    "const [syncMessage, setSyncMessage] = useState<LocalizedMessage | null>(null);",
    "const [syncError, setSyncError] = useState<LocalizedMessage | null>(null);",
    'translate("generated.syncComplete", {',
    "shells: shellCountLabel(result.results.length, _lang),",
    "{syncMessage.render(language, t)}",
    "{syncError.render(language, t)}",
    "{error.render(language, t)}",
    "const copy = async (text: string, label: () => string, key: string)",
    '() => latest.t("generated.maskedPreviewLabel")',
    'data-testid="generated-preview-masked"',
    'aria-label={t("generated.copyPreviewAria")}', 
    '() => reloadCommandLabel(result.shell, latest.language())',
    '() => reloadCommandLabel(shell, latest.language())',
    'setCopyError(localized((_lang, translate) => translate("generated.copyFailed", { label: label(), error: String(reason) })))',
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }
  assert.ok((generated.match(/setCopiedKey\(key\);/g) ?? []).length >= 3,
    "copy feedback re-arms copiedKey after a language switch cleared it mid-copy");

  const doctor = await source("DoctorPanel");
  const doctorLangEnd = doctor.indexOf("}, [language]);");
  const doctorLang = doctor.slice(doctor.lastIndexOf("useEffect", doctorLangEnd), doctorLangEnd);
  assert.ok(doctorLang.includes("setRescanAnnouncement(null);"));
  for (const fragment of ["setActionError(null);", "setActionNotice(null);", "setCopyError(null);", "setCopyNotice(null);"]) {
    assert.equal(doctorLang.includes(fragment), false, `DoctorPanel language effect must not drop ${fragment}`);
  }
  for (const fragment of [
    "const [actionError, setActionError] = useState<LocalizedMessage | null>(null);",
    "const [actionNotice, setActionNotice] = useState<LocalizedMessage | null>(null);",
    "const [copyError, setCopyError] = useState<LocalizedMessage | null>(null);",
    "const [copyNotice, setCopyNotice] = useState<LocalizedMessage | null>(null);",
    "const copy = useCallback(async (text: string, label: () => string, key: string)",
    '() => latest.t("doctor.labelSuggestion")',
    '() => latest.t("doctor.labelOverrideMetadata")',
    'latest.t("doctor.rescanComplete"',
    "{actionError.render(language, t)}",
    "{actionNotice.render(language, t)}",
    "{copyError.render(language, t)}",
    "{copyNotice.render(language, t)}",
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }

  // Slow async continuations still read the latest translator/language for
  // announcements and labels (copy/completion), while message state re-renders.
  const languageFile = await readFile(new URL("./language.tsx", import.meta.url), "utf8");
  assert.ok(languageFile.includes("export function useLatestI18n(): LatestI18n"));
  assert.ok(languageFile.includes("language: () => current.current.language"));
  assert.ok(languageFile.includes("t: (key, params) => current.current.t(key, params)"));
  assert.ok(panel.includes("const latest = useLatestI18n();"));
  assert.ok(panel.includes('latest.t("shellSetup.shellPreviewReady", { shell: shellLabel(shell, latest.language()) })'));
  assert.ok(panel.includes('latest.t("shellSetup.shellResultReady", { shell: shellLabel(shell, latest.language()) })'));
  assert.ok(wizard.includes("const latest = useLatestI18n();"));
  assert.ok(wizard.includes('latest.t("shellSetup.wizardPreviewReady"'));
  assert.ok(wizard.includes('latest.t("shellSetup.wizardResultReady"'));
  const settingsPanel = await source("SettingsPanel");
  assert.ok(settingsPanel.includes("const latest = useLatestI18n();"));
  assert.ok(settingsPanel.includes('translateFn("settings.saved", { directory: stored.config_directory })'));
});

test("C2: Settings no longer pins an anchor nav; shell focus reveal stays scroller-only", async () => {
  // revealInMainScroll adjusts only the scroller's scrollTop, preserving the inset.
  const scroller = { scrollTop: 100, getBoundingClientRect: () => ({ top: 10 }) } as unknown as HTMLElement;
  const target = { closest: () => scroller, getBoundingClientRect: () => ({ top: 50 }) } as unknown as HTMLElement;
  revealInMainScroll(target, 64);
  assert.equal(scroller.scrollTop, 76);
  scroller.scrollTop = 20;
  revealInMainScroll({
    closest: () => scroller,
    getBoundingClientRect: () => ({ top: -50 }),
  } as unknown as HTMLElement, 0);
  assert.equal(scroller.scrollTop, 0, "clamped at the top, still without touching any other container");
  let fellBack = false;
  revealInMainScroll({
    closest: () => null,
    getBoundingClientRect: () => ({ top: 10 }),
    scrollIntoView: () => { fellBack = true; },
  } as unknown as HTMLElement, 64);
  assert.equal(fellBack, true, "elements outside the main scroller keep the scrollIntoView fallback");
  revealInMainScroll(null);

  const lib = await readFile(new URL("./lib.ts", import.meta.url), "utf8");
  assert.ok(lib.includes("export function revealInMainScroll(element: HTMLElement | null, inset = 0): void {"));
  assert.equal(lib.includes("stickyNavScrollDelta"), false,
    "the dead focusin correction helper must be removed");

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of ["revealInMainScroll(main)"]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  assert.equal(app.includes("stickyNavScrollDelta"), false);
  assert.equal(app.includes("onFocusIn"), false);
  assert.equal(app.includes('addEventListener("focusin"'), false);
  assert.equal(app.includes("page-section-nav"), false, "the sticky anchor pill nav is removed (M-13)");
  assert.equal(app.includes("sectionNavRef"), false, "no sticky nav measurement remains in App");

  const css = await stylesText();
  assert.equal(css.includes(".page-section-nav"), false, "the sticky anchor pill style is removed");
  const mainScroll = ruleBody(css, ".main-scroll {");
  assert.match(mainScroll, /position:\s*relative;/);
  assert.equal(mainScroll.includes("scroll-padding-top"), false,
    "scroll-padding-top must not stack with the sticky Settings navigation");
  const settingsNav = ruleBody(css, ".settings-nav {");
  assert.match(settingsNav, /position:\s*sticky;/);
  assert.match(settingsNav, /top:\s*var\(--space-4\);/);

  const shellPanel = await source("ShellSettingsPanel");
  assert.ok(shellPanel.includes("revealInMainScroll(headingRef.current, stickySectionOffset(headingRef.current))"));
  assert.equal(shellPanel.includes("scrollIntoView"), false,
    "Shell settings focusToken scrolls only the main scroller");
});

test("C3: heading hierarchy stays contiguous and first-run/banner containers are regions", async () => {
  const wizard = await source("ShellSetupWizard");
  assert.ok(wizard.includes('<h2 id="shell-setup-title" className="modal-title" ref={titleRef} tabIndex={-1}>'));
  assert.equal(wizard.includes("<h1"), false, "the first-run wizard must not add a second page h1");
  assert.equal((wizard.match(/<h2/g) || []).length, 1, "the onboarding modal has a single h2 title; steps use h3");
  assert.ok(wizard.includes('<h3 id="shell-preview-title"') && wizard.includes('<h3 id="shell-result-title"'),
    "onboarding step headings are h3 under the modal h2");
  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes('<h3>{t("uninstall.kept")}</h3>'));
  assert.ok(uninstall.includes('<h3>{t("uninstall.removed")}</h3>'));
  const riskStart = uninstall.indexOf('<div className="risk-summary"');
  const riskEnd = uninstall.indexOf('<p className="boundary-note"', riskStart);
  assert.ok(riskStart > 0 && riskEnd > riskStart);
  const riskBlock = uninstall.slice(riskStart, riskEnd);
  assert.equal(/<h4/.test(riskBlock), false, "Kept/Removed must not skip from h2 to h4");
  const banner = await source("ShellStartupBanner");
  assert.ok(banner.includes('<p className="shell-result-shell">{shellText}</p>'));
  assert.ok(banner.includes('<details className="shell-result-details">'));
  assert.ok(banner.includes('t("shellSetup.copyReload")'));
  assert.equal(/<h[1-6]/.test(banner), false, "startup banner rows must not precede the page h1 with headings");
  assert.ok(wizard.includes('className="shell-setup-wizard"'), "the onboarding modal carries the wizard class");
  assert.ok(wizard.includes('labelledBy="shell-setup-title"'),
    "the modal is named by its single title heading");
  assert.ok(wizard.includes('testId="shell-setup-wizard"'));
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.ok(app.includes('data-testid="shell-setup-banner"'));
  assert.equal(app.includes("shellSetup.wizardRegion"), false,
    "the outer wrapper must not create a nested duplicate wizard region");
  assert.match(banner, /className="shell-startup-banners"\s+data-testid="shell-startup-banner"\s+role="region"\s+aria-label=\{t\("shellSetup\.bannerRegion"\)\}/);
  const css = await stylesText();
  assert.match(ruleBody(css, ".risk-column h3 {"), /margin: 0 0 var\(--space-2\);/);
  assert.match(ruleBody(css, ".risk-column h3 {"), /font-size: var\(--font-md\);/,
    "the h3 Kept/Removed titles keep the former h4 size");
  assert.match(css, /\.shell-result-shell \{ margin: var\(--space-2\) 0 var\(--space-1\); font-size: var\(--font-md\); font-weight: 700; \}/);
  assert.match(css, /\.shell-preview \.section-title, \.shell-result \.section-title \{ margin: 0 0 var\(--space-2\); font-size: var\(--font-xl\); font-weight: 700; line-height: 1\.25; \}/);
  assert.equal(css.includes(".shell-result-item h4"), false, "the dead h4 outcome rule must be removed");
  assert.match(css, /h1, \.page-title \{ font-size: var\(--font-page\); font-weight: 600; \}/,
    "the page title uses the 22px/600 scale");
  assert.match(css, /\.page-title\[tabindex="-1"\]:focus-visible \{ outline: none; \}/);
  assert.match(css, /:where\(button, input, select, textarea, summary, a, \[tabindex\]\):focus-visible/);
});

test("C4: status and alert roles wrap only text, never buttons or nested live regions", async () => {
  const banner = await source("ShellStartupBanner");
  assert.match(banner, /className=\{`shell-banner \$\{outcomeFailed \? "shell-banner-warning" : "shell-banner-info"\}`\}\s+data-testid="shell-setup-outcomes"\s+>/);
  assert.ok(banner.includes('<div className="shell-result-summary" role={outcomeFailed ? "alert" : "status"}>'));
  const summaryStart = banner.indexOf('<div className="shell-result-summary"');
  const actionsStart = banner.indexOf('className="shell-result-actions"', summaryStart);
  assert.ok(summaryStart > 0 && actionsStart > summaryStart,
    "outcomes keep a text-only live region ahead of the action controls");
  const liveRegion = banner.slice(summaryStart, actionsStart);
  assert.equal((liveRegion.match(/role=/g) ?? []).length, 1,
    "the outcomes live region carries exactly one role and no nested live regions");
  for (const forbidden of ["<button", "<details", "<summary", "<pre", "role=\"alert\"", "role=\"status\""]) {
    assert.equal(liveRegion.includes(forbidden), false,
      `outcomes live region must not contain ${forbidden}`);
  }
  assert.ok(banner.includes('<div className="shell-result-actions"'));
  assert.ok(banner.indexOf("setupOutcomeLoaderErrorText(outcome, language)") > actionsStart,
    "loader failure reasons render visibly outside the live region");
  assert.equal((banner.match(/className="shell-banner-body" role="status">/g) ?? []).length, 2,
    "not-configured and detected banners place the status role on the text block");
  assert.match(banner, /className="shell-banner shell-banner-warning" data-testid="shell-invalid-banner">\s+<div className="shell-banner-body" role="alert">/);
  assert.equal(/className="shell-banner shell-banner-info" role="status"/.test(banner), false,
    "banner status roles must not sit on the row that contains buttons");
  assert.equal(/className="shell-banner shell-banner-warning" role="alert"/.test(banner), false,
    "invalid banner alert roles must not sit on the row that contains buttons");
  assert.equal(/data-testid="shell-setup-outcomes"\s+role=/.test(banner), false,
    "the outcomes row keeps its test id but moves the live role inward");

  const generated = await source("GeneratedFilePanel");
  assert.equal(generated.includes('aria-live="polite"'), false,
    "the results list must not be a live region");
  assert.ok(generated.includes('<div className="sync-results">'));
  assert.ok(generated.includes('className={syncRun?.failed ? "form-error" : "sync-status-line"} role="status"'));
  assert.ok(generated.includes('<details className="sync-error-detail">'));
  const resultsStart = generated.indexOf('<div className="sync-results">');
  const resultsEnd = generated.indexOf('<details className="sync-more">', resultsStart);
  assert.ok(resultsStart > 0 && resultsEnd > resultsStart, "sync results precede the collapsed static cards");
  const results = generated.slice(resultsStart, resultsEnd);
  assert.equal(results.includes("aria-live"), false, "no nested live attribute survives on the result list");

  const uninstall = await source("UninstallPanel");
  assert.ok(uninstall.includes('<p className="form-error" role="alert">{t("uninstall.blockedConfirm")}</p>'));
  assert.ok(uninstall.includes("choice-card") && uninstall.includes('t("uninstall.retainSummary")')
    && uninstall.includes('t("uninstall.purgeSummary")'));
  assert.equal(uninstall.includes("uninstall.confirmPurgeHint"), false,
    "the old always-visible hint is replaced by the dialog copy");
});

test("C5: the sidebar status trigger uses the shared focus ring and the bottom drawer is gone", async () => {
  const css = await stylesText();
  assert.match(css, /:where\(button, input, select, textarea, summary, a, \[tabindex\]\):focus-visible \{\s*outline: 3px solid var\(--focus-ring\);\s*outline-offset: 2px;\s*\}/,
    "the shared focus ring remains 3px for all controls");
  assert.equal(css.includes(".status-drawer"), false, "the removed bottom drawer leaves no dead styles");
  assert.match(ruleBody(css, ".sidebar-status-button {"), /min-height:\s*var\(--control-h-sm\);/);
  assert.match(ruleBody(css, ".sidebar-status-button {"), /border-radius:\s*var\(--radius-sm\);/);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.ok(app.includes('className="sidebar-status-button"'));
  assert.equal(app.includes('className="status-drawer"'), false);
});

test("C6: identifier and form fields opt out of spellcheck/autofill and carry names", async () => {
  const wizard = await source("AliasWizard");
  const element = (text: string, marker: string, end = "/>") => {
    const start = text.indexOf(marker);
    assert.ok(start >= 0, `missing ${marker}`);
    const stop = text.indexOf(end, start);
    assert.ok(stop > start, `unterminated ${marker}`);
    return text.slice(start, stop + end.length);
  };
  const nameInput = element(wizard, 'id="alias-name"');
  for (const fragment of [
    'name="alias-name"',
    'autoComplete="off"',
    'autoCapitalize="off"',
    "spellCheck={false}",
    "aria-invalid={nameError ? true : undefined}",
    'aria-describedby={nameError ? "alias-name-error" : undefined}',
  ]) {
    assert.ok(nameInput.includes(fragment), `alias name input is missing ${fragment}`);
  }
  const targetInput = element(wizard, 'id="alias-target"');
  for (const fragment of ['name="alias-target"', 'autoComplete="off"', 'autoCapitalize="off"', "spellCheck={false}"]) {
    assert.ok(targetInput.includes(fragment), `alias target input is missing ${fragment}`);
  }
  assert.ok(wizard.includes('name="alias-target-type"'));
  const description = element(wizard, "<textarea");
  for (const fragment of ['name="alias-description"', 'autoComplete="off"']) {
    assert.ok(description.includes(fragment), `alias description is missing ${fragment}`);
  }
  assert.ok(wizard.includes('name="alias-working-directory"'));
  assert.ok(wizard.includes('name="alias-shells"'));

  const tagInput = await source("TagInput");
  const tagMarker = "id={inputId}";
  const tagIndex = tagInput.indexOf(tagMarker);
  const tagStart = tagInput.lastIndexOf("<input", tagIndex);
  const tagEnd = tagInput.indexOf("/>", tagIndex) + 2;
  assert.ok(tagIndex > 0 && tagStart > 0 && tagEnd > tagStart);
  const tagField = tagInput.slice(tagStart, tagEnd);
  for (const fragment of [
    'name="tag-input"',
    'aria-label={text}',
    'autoComplete="off"',
    'autoCapitalize="off"',
    "spellCheck={false}",
  ]) {
    assert.ok(tagField.includes(fragment), `TagInput field is missing ${fragment}`);
  }

  const search = await source("SearchBar");
  const searchInput = element(search, 'id="alias-search-input"');
  for (const fragment of [
    'id="alias-search-input"',
    'name="alias-search"',
    'type="search"',
    'aria-label={t("aliases.search")}',
    'placeholder={t("aliases.searchPlaceholder")}',
    'autoComplete="off"',
    'autoCapitalize="off"',
    "spellCheck={false}",
  ]) {
    assert.ok(searchInput.includes(fragment), `SearchBar input is missing ${fragment}`);
  }

  const settings = await source("SettingsPanel");
  for (const fragment of [
    'name="config-directory"',
    'name="language"',
    'name="default-shell"',
    'name="backup-keep"',
    'name="log-keep"',
    'name="allow-relative-paths"',
    'name="auto-sync"',
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  assert.ok((settings.match(/autoComplete="off"/g) ?? []).length >= 5,
    "Settings selects/numbers and the read-only config directory disable autocomplete");
  const configBlock = element(settings, 'name="config-directory"');
  assert.ok(configBlock.includes('autoComplete="off"') && configBlock.includes("spellCheck={false}"));

  const importer = await source("ImportPanel");
  const fileInput = element(importer, 'id="import-file-input"');
  for (const fragment of ['id="import-file-input"', 'name="import-file"', 'type="file"', 'className="visually-hidden"', 'accept=".json,.toml"', 'aria-describedby="import-file-label import-file-name"']) {
    assert.ok(fileInput.includes(fragment), `ImportPanel file input is missing ${fragment}`);
  }
});

test("C7: the search box keeps a persistent visible label and wraps inside the toolbar", async () => {
  const search = await source("SearchBar");
  const label = '<label className="search-label" htmlFor="alias-search-input">{t("aliases.search")}</label>';
  assert.ok(search.includes(label), "the visible search label must reference the search input");
  assert.ok(search.indexOf(label) < search.indexOf('id="alias-search-input"'),
    "the label precedes its input in the search bar");
  assert.ok(search.includes('aria-label={t("aliases.search")}'));
  const css = await stylesText();
  const bar = ruleBody(css, ".search-bar {");
  assert.match(bar, /display:\s*flex;/);
  assert.match(bar, /flex-wrap:\s*nowrap;/);
  assert.match(bar, /min-width:\s*0;/);
  assert.match(bar, /max-width:\s*100%;/);
  assert.match(ruleBody(css, ".alias-toolbar {"), /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".alias-count {"), /margin: 0 0 0 auto;/);
  const labelRule = ruleBody(css, ".search-label {");
  assert.match(labelRule, /color:\s*var\(--text-subtle\);/);
  assert.match(labelRule, /font-size:\s*var\(--font-sm\);/);
  assert.match(labelRule, /font-weight:\s*600;/);
  assert.match(labelRule, /white-space:\s*nowrap;/);
});

test("C8: the restriction editor group is named and its fields carry hint/error links", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    '<span id="alias-restriction-label" className="field-label">{t("wizard.restriction")}</span>',
    'aria-labelledby="alias-restriction-label"',
    'aria-describedby={`alias-restriction-hint${fieldErrors.restriction ? " alias-restriction-error" : ""}`}',
    '<p className="hint" id="alias-restriction-hint">{t("wizard.restrictionHint")}</p>',
    'name="alias-restriction-mode"',
    'name="alias-restriction-path"',
    'aria-invalid={fieldErrors.restriction || restrictionPathInvalid ? true : undefined}',
    '"alias-restriction-hint"',
    'fieldErrors.restriction ? "alias-restriction-error" : null',
    'restrictionPathInvalid ? "alias-restriction-input-error" : null',
    'id="alias-restriction-error"',
    'id="alias-restriction-input-error"',
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  const groupStart = wizard.indexOf('className="field field-full restriction-editor"');
  const groupTag = wizard.slice(wizard.lastIndexOf("<div", groupStart), wizard.indexOf(">", groupStart));
  assert.match(groupTag, /role="group"/);
  assert.match(groupTag, /aria-labelledby="alias-restriction-label"/);
  assert.match(groupTag, /aria-describedby=/);
  const modeStart = wizard.indexOf('name="alias-restriction-mode"');
  const modeSelect = wizard.slice(wizard.lastIndexOf("<select", modeStart), wizard.indexOf(">", modeStart));
  assert.equal(modeSelect.includes("aria-invalid"), false,
    "the mode select is always a valid enum; the path input owns the restriction error");
});

test("C9: the light palette declares color-scheme: light", async () => {
  const css = await stylesText();
  const rootStart = css.indexOf(":root {");
  const rootEnd = css.indexOf("}", rootStart) + 1;
  assert.ok(rootStart >= 0 && rootEnd > rootStart);
  assert.match(css.slice(rootStart, rootEnd), /color-scheme:\s*light;/);
  assert.equal(css.includes("prefers-color-scheme: dark"), false,
    "the fix pins native controls to the light palette without adding a dark theme");
});

test("C10: a keyboard skip link precedes the sidebar and targets the main region", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const skip = app.indexOf('className="skip-link"');
  const sidebarUse = app.indexOf("onNavigate={navigate}");
  assert.ok(skip > 0 && sidebarUse > skip, "the skip link must precede the sidebar navigation");
  const sidebarSource = app.slice(app.indexOf("function Sidebar("), app.indexOf("export function AliasesPage"));
  assert.ok(sidebarSource.includes('<nav className="sidebar" aria-label={t("nav.aria")}>'),
    "the sidebar component renders the labelled navigation landmark");
  for (const fragment of [
    'href="#main-content"',
    "event.preventDefault();",
    "const main = pageAreaRef.current;",
    "main.focus({ preventScroll: true });",
    "revealInMainScroll(main);",
    '{i18n.t("nav.skipToMain")}',
    'id="main-content"',
    'ref={pageAreaRef}',
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  assert.equal((app.match(/id="main-content"/g) ?? []).length, 1, "main-content id must stay unique");
  assert.equal((app.match(/<main\b/g) ?? []).length, 1, "only one main landmark may exist");

  const css = await stylesText();
  const skipRule = ruleBody(css, ".skip-link {");
  assert.match(skipRule, /position:\s*fixed;/);
  assert.match(skipRule, /width:\s*1px;/);
  assert.match(skipRule, /height:\s*1px;/);
  assert.match(skipRule, /overflow:\s*hidden;/);
  assert.match(skipRule, /clip-path:\s*inset\(50%\);/);
  assert.match(skipRule, /padding:\s*0;/);
  assert.match(skipRule, /border:\s*0;/);
  assert.match(skipRule, /white-space:\s*nowrap;/);
  assert.match(css, /\.skip-link:focus-visible \{\s*width:\s*auto;\s*height:\s*auto;\s*overflow:\s*visible;\s*clip-path:\s*none;\s*outline: 3px solid var\(--focus-ring-on-dark\);\s*outline-offset:\s*2px;[\s\S]*?\}/);
  assert.match(css, /\.skip-link:focus-visible \{[\s\S]*?border: 1px solid var\(--focus-ring-on-dark\);/);
  assert.match(css, /main\[tabindex="-1"\]:focus-visible \{ outline: none; \}/);

  const token = (name: string) => css.match(new RegExp(`--${name}:\\s*(#[0-9a-fA-F]{3,8});`))?.[1] ?? "";
  const luminance = (hex: string) => {
    const value = hex.replace("#", "");
    const full = value.length === 3 ? value.split("").map((char) => char + char).join("") : value;
    const channels = [0, 2, 4]
      .map((offset) => parseInt(full.slice(offset, offset + 2), 16) / 255)
      .map((channel) => (channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4));
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
  };
  const contrast = (one: string, two: string) => {
    const a = luminance(one);
    const b = luminance(two);
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  };
  assert.ok(contrast(token("focus-ring-on-dark"), token("accent-strong")) >= 3,
    "the skip link focus ring must reach 3:1 against its accent background");
  assert.match(css, /--focus-ring-on-dark:\s*#8ab4ff;/);
  assert.match(css, /--surface-sidebar:\s*#fafafa;/);
});

test("C2 follow-up: ShellSettingsPanel focusToken reacts only to token changes", async () => {
  const panel = await source("ShellSettingsPanel");
  const loadStart = panel.indexOf("const load = useCallback");
  const loadEnd = panel.indexOf("// Adopt only", loadStart);
  assert.ok(loadStart > 0 && loadEnd > loadStart);
  const loadBody = panel.slice(loadStart, loadEnd);
  assert.ok(loadBody.includes("}, [latest]);"), "load identity must stay stable across language switches");
  assert.equal(loadBody.includes("}, [t]);"), false, "a translated load callback rebuilds on every language switch");
  for (const fragment of [
    "const loadRef = useRef(load);",
    "loadRef.current = load;",
    "const statusesRef = useRef(statuses);",
    "statusesRef.current = statuses;",
    "if (focusToken <= 0) return;",
    "revealInMainScroll(headingRef.current, stickySectionOffset(headingRef.current));",
    "headingRef.current?.focus?.();",
    "if (statusesRef.current.length === 0) void loadRef.current();",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  assert.match(panel, /useEffect\(\(\) => \{\s*if \(focusToken <= 0\) return;[\s\S]*?\}, \[focusToken\]\);/);
  assert.equal(panel.includes("[focusToken, statuses.length, load]"), false,
    "language/status changes must not re-run the focus/scroll handoff");
  const focusEffectStart = panel.indexOf("if (focusToken <= 0) return;");
  assert.ok(panel.indexOf("A focus request runs only when the token changes") < focusEffectStart);
  const language = await readFile(new URL("./language.tsx", import.meta.url), "utf8");
  assert.ok(language.includes("const latest = useRef<LatestI18n>({"));
  assert.ok(language.includes("return latest.current;"), "the latest-i18n accessor object must be referentially stable");
});

test("review final: alias load errors stay visible across language switches and never become the empty state", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const start = app.indexOf("export function AliasesPage");
  const end = app.indexOf("export function PlaceholderPage", start);
  const aliases = app.slice(start, end);
  const length = aliases.length;
  assert.ok(start > 0 && end > start && length > 100);
  for (const fragment of [
    "const [loadSucceeded, setLoadSucceeded] = useState(false);",
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    't("aliases.loadError", { error: storageErrorMessage(reason, _lang).message })',
    "{error.render(language, t)}",
    "error || !loadSucceeded ? null : filtered ? (",
    "const syncNotice = syncAutoSync ? autoSyncNotice(syncAutoSync, language, syncOperation) : null;",
    'showAutoSync(result.autoSync, "save");',
    "aliases-load-error-state",
    "aliases.retryLoad",
    'tauriInvoke("open_config_dir")',
    "onOpenDoctor",
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage is missing ${fragment}`);
  }
  assert.equal(/useEffect\(\(\) => \{[^}]*\}, \[language\]\)/.test(aliases), false,
    "the language switch must not clear the load error or auto-sync notice");
  for (const key of ["aliases.loadError", "settings.retryAria", "shellSetup.retryAria"] as const) {
    assert.ok(app.includes(key) || (await readFile(new URL("./components/SettingsPanel.tsx", import.meta.url), "utf8")).includes(key)
      || (await readFile(new URL("./i18n.ts", import.meta.url), "utf8")).includes(`"${key}"`), `missing ${key}`);
  }
});

test("review final: retry buttons use distinct accessible names and restore focus", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    'aria-label={i18n.t("shellSetup.retryAria")}',
    "aria-busy={shellRetrying || undefined}",
    "onClick={() => void retryShellState()}",
    "startupRetryButtonRef",
    "startupRetryFocusTargetRef",
    "const active = document.activeElement;",
    "focusIsLost(active, document.body)",
    "if (focusIsLost(active, document.body) || active === startupRetryButtonRef.current) {",
    'pageAreaRef.current?.querySelector<HTMLElement>(`[data-page="${page}"] h1`)?.focus()',
  ]) {
    assert.ok(app.includes(fragment), `App startup retry is missing ${fragment}`);
  }
  assert.ok(app.includes("aria-label={i18n.t(\"shellSetup.retryAria\")}") && app.includes("aria-busy={shellRetrying || undefined}"));
  const settings = await source("SettingsPanel");
  for (const fragment of [
    'aria-label={t("settings.retryAria")}',
    "const retryButtonRef = useRef<HTMLButtonElement | null>(null);",
    "const loadErrorRef = useRef<HTMLParagraphElement | null>(null);",
    "const retryLoad = async () => {",
    "const activeElement = document.activeElement;",
    "if (focusIsLost(activeElement, document.body)) document.getElementById(\"settings-title\")?.focus();",
    "if (focusIsLost(activeElement, document.body) || activeElement === retryButtonRef.current) {",
    "(retryButtonRef.current ?? loadErrorRef.current)?.focus();",
  ]) {
    assert.ok(settings.includes(fragment), `Settings retry is missing ${fragment}`);
  }
  assert.notEqual("settings.retryAria", "shellSetup.retryAria");
  assert.equal(/if \(target === "title"\) \{\s*document\.getElementById\("settings-title"\)\?\.focus\(\);/.test(settings), false,
    "retry success must check focusIsLost before focusing the Settings title");
  assert.equal(/if \(target === "page"\) \{\s*pageAreaRef\.current\?\.querySelector/.test(app), false,
    "startup retry success must check focusIsLost before focusing the page heading");
});

test("review final: startup notices render inside main before page headings", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const mainMatch = app.match(/<main\s+id="main-content"/);
  const mainOpen = mainMatch?.index ?? -1;
  assert.ok(mainOpen > 0, "main landmark markup must be present");
  for (const marker of [
    'data-testid="shell-setup-banner"',
    "<ShellStartupBanner",
    'data-testid="shell-startup-error"',
    'data-page="aliases"',
  ]) {
    assert.ok(app.indexOf(marker) > mainOpen, `${marker} must render inside <main>`);
  }
  // F2-14: the deferred external-language notice is rendered once, next to the
  // Settings save bar, not duplicated in the top notice area.
  assert.equal(app.includes('data-testid="language-deferred-notice"'), false,
    "the deferred language notice must not be duplicated at the top of the page");
  const settingsForNotice = await source("SettingsPanel");
  assert.ok(settingsForNotice.includes('data-testid="settings-language-pending"'));
  assert.ok(settingsForNotice.includes('t("settings.externalLanguagePending")'));
  assert.ok(app.indexOf("</main>") > app.indexOf('data-page="settings"'),
    "the main landmark must stay open around the startup notices and pages");
  assert.equal(app.includes('<main id="main-content" className="page-area"'), false,
    "the old main-opening tag before the notices must be removed");
  const css = await stylesText();
  assert.match(css, /\.page-area\.has-startup-notices \{ padding-top: 0; \}/);
  assert.match(css, /\.page-area\.has-startup-notices > div\[data-page\] \{ padding-top: var\(--space-6\); \}/);
  assert.match(css, /\.page-area > \.shell-startup-banners \{ padding: var\(--space-4\) 0 0; width: 100%; max-width: var\(--content-max\); margin-inline: auto; flex: 0 0 auto; \}/);
  const wizard = await source("ShellSetupWizard");
  assert.ok(wizard.includes("<Modal"), "the first-run wizard is a modal dialog rather than an in-page heading block");
  const banner = await source("ShellStartupBanner");
  assert.equal(/<h[1-6]\b/.test(banner), false,
    "startup banner uses non-heading shell labels so the page h1 comes first in DOM order");
});

test("review final: GeneratedFilePanel runSync is request-token guarded", async () => {
  const generated = await source("GeneratedFilePanel");
  const start = generated.indexOf("const runSync = async");
  const end = generated.indexOf("const copy = async", start);
  assert.ok(start > 0 && end > start);
  const body = generated.slice(start, end);
  for (const fragment of [
    "const token = ++requestToken.current;",
    'const result = normalizeSyncRun(await tauriInvoke("sync_aliases", syncAliasesArgs()));',
    "if (requestToken.current !== token) return;",
    "setSyncRun(result);",
    "if (requestToken.current !== token) return;",
    "if (requestToken.current === token) {",
    "setBusy((current) => (current === \"sync_aliases\" ? null : current));",
  ]) {
    assert.ok(body.includes(fragment), `runSync is missing ${fragment}`);
  }
  assert.ok(body.indexOf("if (requestToken.current !== token) return;") < body.indexOf("setSyncRun(result);"),
    "a stale sync response must not overwrite state");
  assert.ok(body.lastIndexOf("if (requestToken.current !== token) return;") < body.indexOf("setSyncRun(null);"),
    "a stale sync rejection must not write the error");
  const changeStart = generated.indexOf("const changeShell = ");
  const change = generated.slice(changeStart, generated.indexOf("const run = async", changeStart));
  assert.ok(change.includes("requestToken.current += 1;") && change.includes("setBusy(null);"),
    "switching shells cancels an in-flight sync");
});


test("review final 3: startup Retry opens the first-run wizard once and reports loading", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    "const startupRetryFocusTargetRef = useRef<\"page\" | \"retry\" | \"wizard\" | null>(null);",
    "if (state?.firstRun) {",
    "setShowShellWizard(true);",
    "startupRetryFocusTargetRef.current = \"wizard\";",
    'if (focusIsLost(active, document.body)) document.getElementById("shell-setup-title")?.focus();',
    '{shellRetrying && <p role="status" className="hint">{i18n.t("common.loading")}</p>}',
  ]) {
    assert.ok(app.includes(fragment), `App startup retry first-run handling is missing ${fragment}`);
  }
  const loadStart = app.indexOf("const loadShellState = useCallback(async () => {");
  const retryStart = app.indexOf("const retryShellState = async");
  assert.ok(loadStart > 0 && retryStart > loadStart);
  assert.equal(app.slice(loadStart, retryStart).includes("setShowShellWizard"), false,
    "ordinary refreshes must not reopen the wizard after Skip/Close");
  assert.equal((app.match(/setShowShellWizard\(true\)/g) ?? []).length, 2,
    "the wizard opens only on the initial first_run read or the explicit Retry path");
});

test("review final 3: AliasWizard preview errors survive language switches via LocalizedMessage", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const [previewError, setPreviewError] = useState<LocalizedMessage | null>(null);",
    'setPreviewError(localized((lang) => validateAliasDraft(finalized, lang, { allowRelativePaths, platform }).join(" ")))',
    "setPreviewError(localized(() => String(reason)))",
    '{previewError && <p className="form-error" role="alert">{t("wizard.previewFailed", { error: previewError.render(language, t) })}</p>}',
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard preview error handling is missing ${fragment}`);
  }
  const wizardLangEnd = wizard.indexOf("}, [language]);");
  const wizardLangStart = wizard.lastIndexOf("useEffect", wizardLangEnd);
  const wizardLang = wizard.slice(wizardLangStart, wizardLangEnd);
  assert.equal(wizardLang.includes("setPreviewError(null);"), false,
    "preview errors must be retained and retranslated on a language switch");
  assert.ok(wizardLang.includes("setFieldErrors(next);")
    && wizardLang.includes('setError(localized((_lang, translate) => translate("wizard.validationSummary")))'),
    "field validation errors are recomputed in the new language");
});


// ── acceptance-defect regressions (Ubuntu UX review) ──────────────

test("M-14: relative working directories follow allow_relative_paths in validation", () => {
  const relative = { ...baseAlias(), working_directory: "relative/dir" };
  const issues = aliasDraftIssues(relative, "en", { platform: "posix" });
  assert.deepEqual(issues, [{
    field: "working_directory",
    message: "Working directory must be an absolute path (a leading ~ is expanded to your home directory on save; for example /home/user/project). Enable “Allow relative paths” in Settings to allow a relative path.",
  }]);
  assert.deepEqual(aliasDraftIssues(relative, "en", { platform: "posix", allowRelativePaths: true }), [],
    "allow_relative_paths=true permits a relative working directory");
  assert.equal(validateAliasDraft(relative, "zh", { platform: "posix" })[0], "工作目录必须是绝对路径（保存时开头的 ~ 会展开为主目录，例如 /home/user/project）。如需使用相对路径，请在设置中启用“允许相对路径”。");
  for (const absolute of ["/tmp/work", "~/work", "~"]) {
    assert.deepEqual(aliasDraftIssues({ ...baseAlias(), working_directory: absolute }, "en", { platform: "posix" }), [], absolute);
  }
  // Platform-aware: a Windows drive path is not absolute on POSIX and vice versa.
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "C:\\work" }, "en", { platform: "posix" }).length, 1);
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "C:\\work" }, "en", { platform: "windows" }).length, 0);
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "/tmp/work" }, "en", { platform: "windows" }).length, 1);
  for (const empty of [null, "", "   "]) {
    assert.deepEqual(aliasDraftIssues({ ...baseAlias(), working_directory: empty }, "en", { platform: "posix" }), []);
  }
  assert.equal(isAbsoluteWorkingDirectory("~/project", "posix"), true);
  assert.equal(isAbsoluteWorkingDirectory("relative", "posix"), false);
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "~other/project" }, "en", { platform: "posix", allowRelativePaths: true }).length, 1,
    "~user is rejected even when relative paths are allowed");

  // The wizard wires the platform placeholder, the per-field error and the policy.
  return source("AliasWizard").then((wizard) => {
    for (const fragment of [
      "allowRelativePaths = false",
      "cwdPlaceholder(language, platform)",
      'id="alias-working-directory"',
      "aria-invalid={fieldErrors.working_directory ? true : undefined}",
      'id="alias-working-directory-error"',
      'id="alias-working-directory-hint"',
      "wizard.workingDirectoryHint",
      "wizard.workingDirectoryRelativeAllowed",
      "aliasDraftIssues(finalized, language, { allowRelativePaths, platform })",
    ]) {
      assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
    }
    assert.equal(wizard.includes('placeholder={t("wizard.cwdPlaceholder")}'), false,
      "the Linux placeholder must not be the Windows-only example");
  });
});

test("C-03: working-directory placeholder follows the host platform in both languages", () => {
  assert.equal(cwdPlaceholder("en", "posix"), "e.g. /home/user/project");
  assert.equal(cwdPlaceholder("zh", "posix"), "例如 /home/user/project");
  assert.equal(cwdPlaceholder("en", "windows"), "e.g. C:\\projects\\example");
  assert.equal(cwdPlaceholder("zh", "windows"), "例如 C:\\projects\\example");
  assert.doesNotMatch(cwdPlaceholder("en", "posix"), /^C:/);
  assert.match(cwdPlaceholder("zh", "posix"), /[一-鿿]/);
});

test("C-05: Add directory rejects relative restriction paths immediately", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const [restrictionPathInvalid, setRestrictionPathInvalid] = useState(false);",
    "if (!isAbsolutePath(path, platform)) {",
    "setRestrictionPathInvalid(true);",
    'id="alias-restriction-input-error"',
    "wizard.restrictionPathAbsolute",
    "setRestrictionPathInvalid(false)",
    "restrictionPathInvalid ? true : undefined",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  // The helper the immediate check relies on is platform-aware.
  assert.equal(isAbsolutePath("/srv/work", "posix"), true);
  assert.equal(isAbsolutePath("relative/path", "posix"), false);
  assert.equal(isAbsolutePath("C:\\work", "windows"), true);
});

test("F2-08: preflight with disabled shells names each specific shell", () => {
  const disabledOnly = {
    ok: false,
    problems: [{ shell: "bash", code: "shell_disabled", message: "raw", loaderTarget: null }],
  };
  const en = preflightMessage(disabledOnly, "en");
  assert.match(en, /Bash is not enabled in shell integration/);
  assert.match(en, /would not load/);
  assert.deepEqual(preflightDisabledShells(disabledOnly), ["bash"]);
  assert.match(preflightMessage(disabledOnly, "zh"), /Bash 未启用 Shell 集成/);
  const both = {
    ok: false,
    problems: [
      { shell: "bash", code: "shell_disabled", message: "raw", loaderTarget: null },
      { shell: "zsh", code: "shell_disabled", message: "raw", loaderTarget: null },
    ],
  };
  const bothText = preflightMessage(both, "en");
  assert.match(bothText, /Bash is not enabled/);
  assert.match(bothText, /Zsh is not enabled/);
  assert.deepEqual(preflightDisabledShells(both), ["bash", "zsh"]);
  const mixed = {
    ok: false,
    problems: [
      { shell: "bash", code: "shell_disabled", message: "raw", loaderTarget: null },
      { shell: "zsh", code: "loader_missing", message: "raw", loaderTarget: "/home/me/.zshrc" },
    ],
  };
  assert.match(preflightMessage(mixed, "en"), /Bash is not enabled/);
  assert.match(preflightMessage(mixed, "en"), /Zsh has no installed loader block/);

  return source("AliasWizard").then((wizard) => {
    for (const fragment of [
      "const noEnabledShells = shellStatuses.length > 0 && shellStatuses.every((status) => !status.enabled);",
      'data-testid="wizard-no-enabled-shell"',
      "wizard.noEnabledShellTitle",
      "wizard.noEnabledShellBody",
      "preflight.openSetup",
    ]) {
      assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
    }
  });
});

test("M-09: the alias wizard guards unsaved drafts like Settings", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const [pendingDiscard, setPendingDiscard] = useState(false);",
    "const initialSnapshot = useRef<string>",
    "const dirty = draftSnapshot(currentDraft()) !== initialSnapshot.current;",
    "const requestCancel = () => {",
    "if (dirty) {",
    "setPendingDiscard(true);",
    "keepEditingRef.current?.focus();",
    'data-testid="wizard-discard-confirm"',
    "wizard.discardConfirm",
    "wizard.discardConfirmKeep",
    "wizard.discardConfirmAction",
    "onClick={requestCancel} disabled={saving}",
    "else if (dirty) {",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  // Cancel must not call onCancel directly while a draft may be dirty.
  const cancelButtonStart = wizard.indexOf("ref={cancelButtonRef}");
  const cancelButton = wizard.slice(cancelButtonStart, wizard.indexOf("</button>", cancelButtonStart));
  assert.ok(cancelButton.includes("onClick={requestCancel}"));
  assert.equal(cancelButton.includes("onClick={onCancel}"), false);
});

test("C-01: setup outcome loader errors are localized instead of showing raw 'unsafe path'", () => {
  const coded = normalizeShellSetupOutcome({
    shell: "bash",
    loader_error: "unsafe path",
    loader_error_code: "loader_unsafe",
  });
  const en = setupOutcomeLoaderErrorText(coded, "en");
  assert.match(en ?? "", /unpaired Alias Manager markers/);
  assert.doesNotMatch(en ?? "", /unsafe path/);
  const zh = setupOutcomeLoaderErrorText(coded, "zh");
  assert.match(zh ?? "", /标记不成对/);
  const lines = shellSetupOutcomeLines(coded, "en").join("\n");
  assert.doesNotMatch(lines, /unsafe path/);
  assert.match(lines, /unpaired Alias Manager markers/);

  // Legacy payloads without a structured code still map the known core text.
  const legacy = normalizeShellSetupOutcome({ shell: "bash", loader_error: "unsafe path" });
  assert.match(setupOutcomeLoaderErrorText(legacy, "en") ?? "", /unpaired/);
  const unknown = normalizeShellSetupOutcome({ shell: "bash", loader_error: "disk on fire" });
  assert.equal(setupOutcomeLoaderErrorText(unknown, "en"), "disk on fire");
  assert.equal(setupOutcomeLoaderErrorText(normalizeShellSetupOutcome({ shell: "bash" }), "en"), null);

  return Promise.all([source("ShellStartupBanner"), source("ShellSettingsPanel"), source("ShellSetupWizard")]).then(([banner, panel, setup]) => {
    for (const text of [banner, panel, setup]) {
      assert.ok(text.includes("setupOutcomeLoaderErrorText"));
    }
    assert.equal(banner.includes("<p className=\"form-error\">{outcome.loaderError}</p>"), false,
      "the raw loader error is never rendered verbatim");
    assert.ok(banner.includes("outcome.loaderError && ("), "every loader failure renders a vivid reason block");
    assert.ok(banner.includes("setupOutcomeLoaderErrorText(outcome, language)"),
      "every loader failure shows its localized reason in the default result view (coded or legacy)");
    assert.equal(banner.includes("outcome.loaderError && !outcome.loaderErrorCode"), false,
      "coded loader failures must not hide their reason behind Details");
  });
});

test("M-04: sync failures carry specific codes and localized messages", () => {
  assert.equal(syncMissingTarget("target is missing: C:\\Tools\\app.exe"), "C:\\Tools\\app.exe");
  assert.equal(syncMissingTarget("something else"), "");
  assert.equal(
    syncFailureMessage("sync_target_missing", "en", "target is missing: C:\\Tools\\app.exe"),
    "Target is missing: C:\\Tools\\app.exe",
  );
  assert.equal(
    syncFailureMessage("sync_target_missing", "zh", "target is missing: C:\\Tools\\app.exe"),
    "目标不存在：C:\\Tools\\app.exe",
  );
  assert.equal(syncFailureMessage("sync_target_missing", "en"), "A required target executable is missing. Check the alias target.");
  assert.match(syncFailureMessage("sync_syntax", "en"), /syntax check/i);
  assert.match(syncFailureMessage("sync_syntax", "zh"), /语法检查/);
  assert.match(syncFailureMessage("sync_invalid_alias", "en"), /could not be rendered/);
  assert.match(syncFailureMessage("sync_unsupported", "en"), /no generated definition support/);
  assert.notEqual(syncFailureMessage("sync_syntax", "en"), syncFailureMessage("sync_failed", "en"),
    "syntax failures must not be reported as the generic render error");

  const ok = { shell: "bash", status: "ok", error: null, error_code: null, generated_path: "/cfg/generated/bash.sh", reload_command: "source /cfg/generated/bash.sh", loader_installed: true, loader_error_code: null };
  const failed = { ...ok, status: "failed", error: "target is missing: /no/such/app", error_code: "sync_target_missing", reload_command: "source /cfg/generated/bash.sh" };
  const unsupported = { ...ok, shell: "powershell5", loader_installed: false, loader_error_code: "loader_unsupported", reload_command: ". '/cfg/generated/powershell5.ps1'" };
  assert.equal(showsSyncReloadCommand(ok), true);
  assert.equal(showsSyncReloadCommand(failed), false, "failed result cards hide reload and Copy (M-11)");
  assert.equal(showsSyncReloadCommand(unsupported), false, "no reload command for a shell with no loadable profile");
  assert.equal(showsSyncReloadCommand({ ...ok, reload_command: "" }), false);

  return source("GeneratedFilePanel").then((generated) => {
    for (const fragment of [
      "showsSyncReloadCommand(result)",
      "result.status !== \"failed\" && result.generated_path",
      "syncFailureMessage(result.error_code, language, result.error)",
      "generated.previewMasked",
      'data-testid="generated-preview-masked"',
      'latest.t("generated.maskedPreviewLabel")',
      't("generated.copyPreviewAria")',
    ]) {
      assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
    }
    assert.equal(generated.includes("{result.reload_command && ("), false,
      "reload commands are gated by showsSyncReloadCommand, not shown for every result");
  });
});

test("M-05: generated preview and wizard preview state that sensitive values are masked", async () => {
  const generated = await source("GeneratedFilePanel");
  assert.match(t("en", "generated.previewMasked"), /masked|\*\*\*/);
  assert.match(t("zh", "generated.previewMasked"), /脱敏|\*\*\*/);
  assert.equal(t("en", "generated.copyPreviewAria"), "Copy masked preview");
  assert.equal(t("zh", "generated.copyPreviewAria"), "复制脱敏预览");
  assert.equal(t("en", "generated.maskedPreviewLabel"), "masked preview");
  assert.ok(generated.includes('aria-label={t("generated.copyPreviewAria")}'));
  const wizard = await source("AliasWizard");
  assert.ok(wizard.includes("wizard.previewMaskedHint"));
});

test("M-07/M-08: import report counts only independent warnings and separates completion copy", async () => {
  const report = normalizeImportReport({
    imported: ["ok"],
    skipped: ["dup", "bad", "win"],
    warnings: [
      "name conflict skipped: dup",
      "invalid alias rejected: bad (invalid alias name)",
      "target path cannot run on this platform: win (C:\\Tools\\app.exe)",
      "sensitive environment variable omitted: API_TOKEN",
      "renamed due to name conflict: old -> new",
      "unsupported record skipped: legacy (advanced_shell_mode is not supported)",
    ],
    unsupported: ["legacy"],
    auto_sync: { attempted: false, skipped_reason: "preview" },
  });
  const view = importReportView(report, "en");
  assert.equal(view.entries.length, 3);
  assert.deepEqual(view.entries.map((entry) => entry.reason), [
    "name conflict",
    "invalid alias name: 'bad'",
    "target cannot run on this platform",
  ]);
  assert.deepEqual(view.unsupportedEntries, [
    { name: "legacy", reason: "advanced shell mode is not supported" },
  ], "unsupported rows carry a per-record reason");
  assert.deepEqual(view.warnings, [
    "Sensitive environment variable omitted: API_TOKEN",
    "Renamed due to a name conflict: old → new",
  ], "skipped/invalid/platform/unsupported reasons must not be repeated as warnings");
  assert.deepEqual(view.counts, { imported: 1, skipped: 3, warnings: 2, unsupported: 1 });
  const zhView = importReportView(report, "zh");
  assert.equal(zhView.entries[2].reason, "目标无法在此平台运行");
  assert.equal(zhView.entries[1].reason, "别名名称无效：'bad'");
  assert.equal(zhView.unsupportedEntries[0].reason, "不支持高级 Shell 模式");
  assert.match(zhView.warnings[0], /已忽略敏感环境变量/);
  assert.match(zhView.warnings[1], /重命名/);

  // M-10: unknown fields and raw_shell_command become independent warnings.
  const unknown = importReportView(normalizeImportReport({
    imported: ["a", "b"],
    warnings: [
      "unknown field ignored: future_field on record #2 (b)",
      "unsupported security-sensitive field ignored: raw_shell_command on record #1 (a) (raw shell commands are never imported)",
    ],
  }), "en");
  assert.deepEqual(unknown.warnings, [
    "Unknown field ignored: future_field (record #2 (b))",
    "Security-sensitive field ignored: raw_shell_command (record #1 (a)); raw shell commands are never imported",
  ]);
  assert.equal(unknown.counts.warnings, 2);
  // Nit fix: unknown top-level envelope keys are localized in EN and ZH.
  const topLevel = normalizeImportReport({
    imported: [],
    warnings: ["unknown top-level field ignored: future_top_level"],
  });
  assert.deepEqual(importReportView(topLevel, "en").warnings, [
    "Unknown top-level field ignored: future_top_level",
  ]);
  assert.deepEqual(importReportView(topLevel, "zh").warnings, [
    "已忽略未知顶层字段：future_top_level",
  ]);
  assert.equal(importReportView(topLevel, "zh").counts.warnings, 1);
  // Raw-command target records explain why they were skipped too.
  const raw = importReportView(normalizeImportReport({
    unsupported: ["raw"],
    warnings: ["unsupported record skipped: raw (raw shell commands are not supported)"],
  }), "en");
  assert.deepEqual(raw.unsupportedEntries, [
    { name: "raw", reason: "raw shell commands are not supported" },
  ]);
  assert.deepEqual(raw.warnings, []);

  // M-11 fix: duplicate unsupported records consume matching warnings in order,
  // and the reason comes from the exact trailing `(<code>)` suffix (a record
  // name containing advanced_shell_mode must not misclassify a raw-command skip).
  const duplicates = importReportView(normalizeImportReport({
    unsupported: ["same", "same"],
    warnings: [
      "unsupported record skipped: same (advanced_shell_mode is not supported)",
      "unsupported record skipped: same (raw shell commands are not supported)",
    ],
  }), "en");
  assert.deepEqual(duplicates.unsupportedEntries, [
    { name: "same", reason: "advanced shell mode is not supported" },
    { name: "same", reason: "raw shell commands are not supported" },
  ]);
  assert.deepEqual(duplicates.warnings, [], "unsupported warnings are never repeated as independent warnings");
  const trickyName = importReportView(normalizeImportReport({
    unsupported: ["advanced_shell_mode_alias"],
    warnings: ["unsupported record skipped: advanced_shell_mode_alias (raw shell commands are not supported)"],
  }), "en");
  assert.deepEqual(trickyName.unsupportedEntries, [
    { name: "advanced_shell_mode_alias", reason: "raw shell commands are not supported" },
  ]);
  // Backend sanitized_name parity: control chars are stripped and long names
  // are capped at 128 chars with an ellipsis, so warning matching still works.
  assert.equal(normalizeImportWarningName("bad\u0007name"), "badname");
  assert.equal(normalizeImportWarningName(""), "<unnamed>");
  const longName = "x".repeat(130);
  assert.equal(normalizeImportWarningName(longName), `${"x".repeat(128)}\u2026`);
  const longReport = importReportView(normalizeImportReport({
    unsupported: [longName],
    warnings: [`unsupported record skipped: ${"x".repeat(128)}\u2026 (raw shell commands are not supported)`],
  }), "zh");
  assert.deepEqual(longReport.unsupportedEntries, [
    { name: longName, reason: "不支持原始 Shell 命令" },
  ]);
  assert.deepEqual(
    importUnsupportedEntries(normalizeImportReport({
      unsupported: ["b", "a"],
      warnings: [
        "unsupported record skipped: a (advanced_shell_mode is not supported)",
        "unsupported record skipped: b (raw shell commands are not supported)",
      ],
    }), "en"),
    [
      { name: "b", reason: "raw shell commands are not supported" },
      { name: "a", reason: "advanced shell mode is not supported" },
    ],
  );

  // Nit fix: skipped-name matching mirrors backend sanitized_name (no trim,
  // control characters stripped) while the row keeps its trimmed display name.
  for (const [rawName, warning] of [
    [" bad", "invalid alias rejected:  bad (invalid alias name)"],
    [" bad", "invalid alias rejected:  bad (invalid alias name)"],
  ] as const) {
    const display = rawName.trim();
    const report = normalizeImportReport({ skipped: [rawName], warnings: [warning] });
    const view = importReportView(report, "en");
    assert.deepEqual(view.entries, [{ name: display, reason: `invalid alias name: '${display}'` }], rawName);
    assert.deepEqual(view.warnings, [], `warning must not be duplicated as independent: ${rawName}`);
    const zh = importReportView(report, "zh");
    assert.deepEqual(zh.entries, [{ name: display, reason: `别名名称无效：'${display}'` }], rawName);
    assert.deepEqual(zh.warnings, [], rawName);
  }

  // All-conflict file: Skipped list explains everything, Warnings is empty.
  const allConflict = normalizeImportReport({
    imported: [],
    skipped: ["a", "b"],
    warnings: ["name conflict skipped: a", "name conflict skipped: b"],
  });
  const conflictView = importReportView(allConflict, "en");
  assert.equal(conflictView.counts.imported, 0);
  assert.equal(conflictView.counts.warnings, 0, "no duplicated warnings inflate the count");
  assert.equal(conflictView.entries.length, 2);

  assert.equal(t("en", "import.summary", { status: "", imported: 5, skipped: 1, warnings: warningCountLabel(0, "en"), unsupported: 0 }), " 5 to import, 1 skipped, 0 warnings, 0 unsupported.");
  assert.equal(t("en", "import.summary", { status: "", imported: 5, skipped: 1, warnings: warningCountLabel(1, "en"), unsupported: 0 }), " 5 to import, 1 skipped, 1 warning, 0 unsupported.");
  assert.match(t("en", "import.summaryComplete", { status: "", imported: 5, skipped: 1, warnings: warningCountLabel(2, "en"), unsupported: 0 }), /5 imported, 1 skipped, 2 warnings/);
  assert.match(t("zh", "import.summaryComplete", { status: "", imported: 5, skipped: 1, warnings: warningCountLabel(1, "zh"), unsupported: 0 }), /已导入 5 个，跳过 1 个，1 个警告/);
  assert.match(t("en", "import.nothingToImport"), /Nothing to import/);

  return source("ImportPanel").then((importer) => {
    for (const fragment of [
      "const reportView = report ? importReportView(report, language) : null;",
      't(confirmed ? "import.summaryComplete" : "import.summary"',
      "!confirmed && counts.imported === 0",
      'data-testid="import-nothing-to-import"',
      "disabled={!report || confirmed || busy !== null || !counts || counts.imported === 0}",
      "reportView.entries ?? []",
      "reportView.warnings ?? []",
      "import.nothingToImport",
    ]) {
      assert.ok(importer.includes(fragment), `ImportPanel is missing ${fragment}`);
    }
    assert.equal(importer.includes("items={report.warnings}"), false,
      "raw warnings (including skipped duplicates) are never rendered directly");
    assert.equal(importer.includes("importReportCounts"), false);
  });
});

test("m-05: malformed import files show actionable copy with raw serde text in technical detail", async () => {
  const raw = "serialization error: invalid type: map, expected a sequence at line 1 column 0";
  const en = importFailureMessage(raw, "en");
  assert.equal(en.text, t("en", "import.parseError"));
  assert.equal(en.detail, raw);
  assert.doesNotMatch(en.text, /serialization error/);
  const zh = importFailureMessage(raw, "zh");
  assert.equal(zh.text, t("zh", "import.parseError"));
  assert.match(zh.text, /解析/);
  assert.deepEqual(importFailureMessage("boom", "en"), { text: "boom", detail: null });

  // M-11 fix: real backend AliasError::Config strings (prefixed with
  // "configuration error: ") must also map to localized copy in EN and ZH,
  // never rendering raw English parse text as the primary message.
  for (const backend of [
    "configuration error: invalid JSON export",
    "configuration error: invalid TOML export",
    "configuration error: not a valid Alias Manager export: expected an object with `aliases` or an array of records",
    "configuration error: not a valid Alias Manager export: missing or invalid `format_version`",
    "configuration error: unsupported format_version: 99",
    "configuration error: not a valid Alias Manager export: record #2 (second): missing field `record_checksum`; record checksum missing - not a valid Alias Manager export or the record was edited",
  ]) {
    const enResult = importFailureMessage(backend, "en");
    assert.equal(enResult.text, t("en", "import.parseError"), backend);
    assert.equal(enResult.detail, backend);
    assert.doesNotMatch(enResult.text, /configuration error|not a valid/i, backend);
    const zhResult = importFailureMessage(backend, "zh");
    assert.equal(zhResult.text, t("zh", "import.parseError"), backend);
    assert.match(zhResult.text, /解析/, backend);
    assert.equal(zhResult.detail, backend);
  }
  const importer = await source("ImportPanel");
  for (const fragment of [
    "importFailureMessage",
    "const [errorDetail, setErrorDetail] = useState<string | null>(null);",
    "import.technicalDetail",
    "{errorDetail}",
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel is missing ${fragment}`);
  }
});

test("C-07: Doctor findings sort errors before warnings and ties by shell", () => {
  const sorted = normalizeDoctorFindings([
    { shell: "zsh", severity: "warning", code: "generated_missing", message: "m1" },
    { shell: "zsh", severity: "error", code: "sync_failed", message: "m2" },
    { shell: "bash", severity: "warning", code: "stale", message: "m3" },
    { shell: null, severity: "info", code: "custom", message: "m4" },
    { shell: "bash", severity: "warning", code: "generated_missing", message: "m5" },
  ]);
  assert.deepEqual(sorted.map((finding) => `${finding.severity}:${finding.shell ?? "global"}:${finding.code}`), [
    "error:zsh:sync_failed",
    "warning:bash:generated_missing",
    "warning:bash:stale",
    "warning:zsh:generated_missing",
    "info:global:custom",
  ]);
  // Input order must no longer matter.
  const reversed = [...sorted].reverse();
  assert.deepEqual(normalizeDoctorFindings(reversed).map((finding) => finding.code), sorted.map((finding) => finding.code));
});

test("m-03/m-04/N-06: Doctor hides duplicate code labels, shows visible rescan feedback, and explains manual boundary once", async () => {
  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "const codeLabel = findingCodeLabel(finding.code, language);",
    "codeLabel !== text.title",
    "doctor.findingCode",
    "finding-code-detail",
    "const [rescanNotice, setRescanNotice] = useState<LocalizedMessage | null>(null);",
    'data-testid="doctor-rescan-notice"',
    "rescanNotice.render(language, t)",
    "setRescanNotice(localized(",
    'data-testid="doctor-manual-hint"',
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }
  assert.equal((doctor.match(/t\("doctor\.manualHint"\)/g) ?? []).length, 1,
    "the manual hint is shown once at page level, not repeated under every finding");
  assert.equal(doctor.includes("findingCodeLabel(finding.code, language)}</span>"), false,
    "known finding codes no longer repeat the localized title");
  const manualIndex = doctor.indexOf('data-testid="doctor-manual-hint"');
  const listIndex = doctor.indexOf('className="finding-list"');
  assert.ok(manualIndex > 0 && manualIndex < listIndex);
  // Known codes localize identically for title and code, unknown codes differ.
  const known = normalizeDoctorFindings([{ code: "stale", severity: "warning", message: "m", action: "执行同步" }])[0];
  assert.equal(findingCodeLabel("stale", "en"), doctorFindingText(known, "en").title);
  const unknown = normalizeDoctorFindings([{ code: "custom_code", severity: "info", message: "m" }])[0];
  assert.equal(findingCodeLabel("custom_code", "en"), doctorFindingText(unknown, "en").title,
    "unknown codes show their raw code as both label and title; the body still lists the code");
});

test("M-12: editor validation errors render inline near the path fields and focus/scroll", async () => {
  const panel = await source("ShellSettingsPanel");
  for (const fragment of [
    "const [editorError, setEditorError] = useState<LocalizedMessage | null>(null);",
    "const [editorErrorToken, setEditorErrorToken] = useState(0);",
    "const editorErrorRef = useRef<HTMLParagraphElement | null>(null);",
    "const showEditorError = (message: LocalizedMessage) => {",
    "element.focus({ preventScroll: true });",
    "revealInMainScroll(element, stickySectionOffset(element));",
    "data-testid={`shell-editor-error-${status.shell}`}",
    "editorError.render(language, t)",
    'aria-invalid={editorError ? true : undefined}',
    "showEditorError(localized((lang, t) => t(\"shellSetup.previewFailed\"",
    "showEditorError(localized((lang, t) => t(\"shellSetup.applyFailed\"",
    "id={`shell-editor-error-${status.shell}`}",
    "aria-describedby={editorError ? `shell-editor-error-${status.shell}` : undefined}",
    "shellSetup.useDefaults",
    "clearAllOverrides",
    "setEditorError(null);",
  ]) {
    assert.ok(panel.includes(fragment), `ShellSettingsPanel is missing ${fragment}`);
  }
  // Preview/apply failures in the editor no longer go to the far-away panel alert.
  const previewStart = panel.indexOf("const preview = async");
  const previewBody = panel.slice(previewStart, panel.indexOf("const startEditing", previewStart));
  assert.ok(previewBody.includes("showEditorError("));
  assert.ok(previewBody.includes('t("shellSetup.previewFailed"'));
  assert.equal(previewBody.includes('t("shellSetup.applyFailed"'), false,
    "a preview failure must not be labelled as a setup failure");
  assert.equal(previewBody.includes("setError(localized("), false);
  assert.equal((panel.match(/aria-describedby=\{editorError \? `shell-editor-error-\$\{status\.shell\}` : undefined\}/g) || []).length, 2,
    "both path inputs describe the inline editor error");
  const applyStart = panel.indexOf("const apply = async");
  const applyBody = panel.slice(applyStart, panel.indexOf("const openLoaderPlan", applyStart));
  assert.ok(applyBody.includes("showEditorError("));
  assert.equal(applyBody.includes("setError(localized("), false);
  // The editor error sits between the path inputs and the use-default hint.
  const errorIndex = panel.indexOf("data-testid={`shell-editor-error-${status.shell}`}");
  assert.ok(panel.indexOf("name={`shell-${status.shell}-profile`}") < errorIndex);
  assert.ok(errorIndex < panel.indexOf("shellSetup.useDefault"));
  // Full custom paths are available via tooltips.
  assert.ok(panel.includes("title={override.executable || status.executable || \"\"}"));
  assert.ok(panel.includes("title={override.profile || status.loader_target || plan?.defaultProfile || \"\"}"));
});

test("m-08: Update setup is disabled when a shell has no profile target", async () => {
  const panel = await source("ShellSettingsPanel");
  assert.match(
    panel,
    /id: "update",\s*label: t\("shellSetup\.update"\),[\s\S]{0,200}disabled: status\.wsl \|\| !status\.loader_target/,
    "Update setup must not open a meaningless editor for PS 5.1 without a profile target",
  );
  assert.match(panel, /id: "loader",[\s\S]{0,260}disabled: status\.wsl \|\| !status\.loader_target/);
});

test("m-01/m-11/N-03: uninstall modes stack vertically and purge needs an explicit acknowledgement", async () => {
  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    "const [purgeAcknowledged, setPurgeAcknowledged] = useState(false);",
    "if (purge && !purgeAcknowledged) return;",
    'className="field-group uninstall-mode"',
    'name="uninstall-purge-acknowledge"',
    "uninstall.purgeCheck",
    "purge && !purgeAcknowledged",
    'className="btn-danger btn-danger-solid"',
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }

  const checkIndex = uninstall.indexOf('name="uninstall-purge-acknowledge"');
  const confirmIndex = uninstall.indexOf('className="btn-danger btn-danger-solid"');
  assert.ok(checkIndex > 0 && checkIndex < confirmIndex, "the acknowledgement precedes Confirm purge");
  assert.equal(t("en", "uninstall.purgeCheck").includes("aliases.db"), false);
  assert.equal(t("en", "uninstall.purgeCheck").includes("purge"), false,
    "the purge acknowledgement uses user language, not CLI jargon");
  assert.equal(aliasCountLabel(1, "en"), "Showing 1 alias");
  assert.equal(aliasCountLabel(3, "en"), "Showing 3 aliases");
  assert.equal(aliasCountLabel(3, "zh"), "当前显示 3 个别名");
  assert.match(t("zh", "uninstall.purgeCheck"), /永久删除/);
  const css = await stylesText();
  assert.match(ruleBody(css, ".uninstall-mode .choice-card {"), /display:\s*flex;/);
  assert.match(ruleBody(css, ".uninstall-mode .choice-card.is-selected {"), /border-color:\s*var\(--accent-border\);/);
  assert.match(ruleBody(css, ".uninstall-mode .choice-card.is-danger.is-selected {"), /border-color:\s*var\(--danger-border\);/);
  assert.match(css, /\.btn-danger-solid,\s*\.btn-danger\.btn-danger-solid \{[^}]*background:\s*var\(--danger\);/);
});

test("N-02: risk summary cards use user language instead of implementation file names", () => {
  const risk = uninstallRiskSummary(true, "en");
  const text = [...risk.kept, ...risk.removed].join(" | ");
  assert.doesNotMatch(text, /\.lock|operation\.journal|aliases\.db/);
  const zhText = [...uninstallRiskSummary(false, "zh").kept, ...uninstallRiskSummary(false, "zh").removed].join(" | ");
  assert.doesNotMatch(zhText, /\.lock|operation\.journal|aliases\.db/);
  // The detailed impact preview still lists the real retained files.
  const plan = normalizeUninstallPreview({
    mode: "retain",
    retainedDataFiles: ["/cfg/aliases.db", "/cfg/aliases.db.open.lock"],
  });
  assert.deepEqual(uninstallRetainedDataFiles(plan), ["/cfg/aliases.db", "/cfg/aliases.db.open.lock"]);
});

test("C-02: a failed save clears the previous success notice; success and failure never coexist", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  const saveStart = aliases.indexOf("const saveAlias = async");
  const saveBody = aliases.slice(saveStart, aliases.indexOf("const toggleEnabled", saveStart));
  assert.ok(saveBody.indexOf("setSyncAutoSync(null);") > saveBody.indexOf("catch (reason)"),
    "a failed save clears the stale success banner");
  const rowErrorStart = aliases.indexOf("const showRowError =");
  const rowErrorBody = aliases.slice(rowErrorStart, aliases.indexOf("const cancelDelete", rowErrorStart));
  assert.ok(rowErrorBody.includes("setSyncAutoSync(null);"));
  assert.ok(aliases.includes("{!error && syncNotice && syncNotice.tone !== \"none\" && ("));
  assert.ok(aliases.includes("setSyncAutoSync(null); setWizard({ mode: \"create\" })"));
  assert.ok(aliases.includes("setSyncAutoSync(null); setWizard({ mode: \"edit\", alias })"));
  // Operation-specific wording flows into the notice.
  assert.ok(aliases.includes('showAutoSync(result.autoSync, "delete")'));
  assert.ok(aliases.includes('showAutoSync(result.autoSync, "toggle")'));
  assert.ok(aliases.includes("autoSyncNotice(syncAutoSync, language, syncOperation)"));
});

test("C-09: auto-sync wording follows the operation (saved / deleted / updated / imported)", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  for (const fragment of [
    'showAutoSync(result.autoSync, "delete")',
    'showAutoSync(result.autoSync, "toggle")',
    'showAutoSync(result.autoSync, "save")',
    'import type { AliasDto, AliasRowAction, AutoSync, AutoSyncOperation,',
  ]) {
    assert.ok(app.includes(fragment), `App is missing ${fragment}`);
  }
  const importer = await source("ImportPanel");
  assert.ok(importer.includes('autoSyncNotice(report.auto_sync, language, "import")'));
  for (const key of ["autoSync.success.delete", "autoSync.success.toggle", "autoSync.success.import", "autoSync.partial.delete", "autoSync.partial.toggle", "autoSync.partial.import", "autoSync.error.delete", "autoSync.error.toggle", "autoSync.error.import"] as const) {
    assert.ok(t("en", key).trim().length > 0, key);
    assert.notEqual(t("en", key), t("zh", key), `${key} must be translated`);
  }
});

test("m-02/N-05/M-15/N-01: list count, limit notice placement, collapsible tags and page order", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  assert.ok(aliases.includes('data-testid="alias-count"'));
  assert.ok(aliases.includes("aliasCountLabel(displayAliases.length, language)"));
  assert.ok(aliases.includes('data-testid="result-limit-notice"'));
  assert.ok(aliases.indexOf('data-testid="result-limit-notice"') < aliases.indexOf("<AliasTable"),
    "the 200-result limit notice sits above the table, not after 200 rows");
  assert.ok(aliases.includes("disabled={loadFailed}"));
  assert.ok(aliases.includes("aliases.importHint"));
  assert.ok(aliases.includes('aria-describedby="aliases-import-hint"'));
  assert.ok(aliases.includes('id="aliases-import-hint"'));

  const facet = await source("TagFacet");
  for (const fragment of [
    "const [open, setOpen] = useState(false);",
    "const [filter, setFilter] = useState(\"\");",
    "aliases.tagsFilterAria",
    "aria-haspopup=\"dialog\"",
    "aria-expanded={open}",
    'role="dialog"',
    "aliases.tagsFilterSearch",
    "aliases.tagsFilterClear",
    "aliases.tagsFilterDone",
    "aliases.tagsFilterEmpty",
    "selected.includes(tag)",
    "toggleTag(selected, tag)",
    "disabled={disabled}",
    "checked={active}",
    "triggerRef.current?.focus()",
  ]) {
    assert.ok(facet.includes(fragment), `TagFacet is missing ${fragment}`);
  }
  assert.equal(facet.includes("aria-pressed"), false);
  assert.equal(t("en", "tagFacet.showAll", { count: 32 }), "Show all 32");
  assert.equal(t("zh", "tagFacet.showFewer"), "收起");

  assert.ok(app.includes("<GeneratedFilePanel />"));
  assert.equal(app.includes("<GeneratedFilePanel /><ImportPanel"), false);
});

test("m-10: corrupt-database state disables filters and offers Retry / Open config folder / Doctor", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  for (const fragment of [
    "const loadFailed = Boolean(error) && !loadSucceeded && !loading;",
    'data-testid="aliases-load-error-state"',
    "aliases.loadErrorTitle",
    "aliases.loadRecoveryHint",
    "aliases.retryLoad",
    "aliases.openConfigDir",
    "aliases.goToDoctor",
    "const openConfigDir = async () => {",
    'tauriInvoke("open_config_dir")',
    "openConfigDirErrorMessage(reason, lang)",
    "const [configDirError, setConfigDirError] = useState<LocalizedMessage | null>(null);",
    'data-testid="open-config-dir-error"',
    'role="group" aria-labelledby="aliases-load-error-title"',
    'id="aliases-load-error-title"',
    "onOpenDoctor",
    "disabled={loadFailed}",
    "{filtersOn && (",
    "aliasFiltersActive(query, fuzzy, selectedTags) || statusFilter !== \"all\"",
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage is missing ${fragment}`);
  }
  assert.ok(app.includes('onOpenDoctor={() => setPage("doctor")}'));
  assert.ok(app.includes("allowRelativePaths={externalSettings?.allow_relative_paths ?? false}"));
  assert.ok(app.includes("onSettingsSaved={handleSettingsSaved}"));
  assert.ok(app.includes("setExternalSettings(saved);"));
  assert.ok(app.includes("const [externalSettings, setExternalSettings] = useState<Settings | null>(null);"));
  assert.equal(t("en", "aliases.loadErrorTitle"), "Aliases could not be loaded");
  assert.match(t("zh", "aliases.loadRecoveryHint"), /重试加载/);
  assert.equal(aliases.includes('tauriInvoke("open_config_dir").catch(() => undefined)'), false,
    "open-folder failures must surface, not be swallowed");
  // F-10: the recovery card is a labelled group, not a second alert region
  // wrapping its buttons; the top load-error alert remains the live region.
  const recoveryStart = aliases.indexOf('data-testid="aliases-load-error-state"');
  const recoveryTagStart = aliases.lastIndexOf("<div", recoveryStart);
  const recoveryTag = aliases.slice(recoveryTagStart, aliases.indexOf(">", recoveryStart));
  assert.equal(recoveryTag.includes('role="alert"'), false);
  assert.ok(recoveryTag.includes('role="group"'));
  assert.ok(recoveryTag.includes('aria-labelledby="aliases-load-error-title"'));
  assert.ok(aliases.includes("{error && !loadFailed && ("));
  assert.ok(aliases.includes('role="alert" className="load-error-title"'));
  assert.ok(aliases.includes("common.technicalDetails"));
});

test("C-10/C-11/m-06/N-04: search placeholder, reload terminology, language hint and status toggle", async () => {
  assert.equal(t("en", "aliases.searchPlaceholder"), "Name, target, description, or tag");
  assert.equal(t("zh", "aliases.searchPlaceholder"), "名称、目标、描述或标签");
  assert.notEqual(t("en", "aliases.searchPlaceholder"), t("en", "aliases.search"));
  assert.notEqual(t("zh", "aliases.searchPlaceholder"), t("zh", "aliases.search"));
  const search = await source("SearchBar");
  assert.ok(search.includes('placeholder={t("aliases.searchPlaceholder")}'));
  assert.ok(search.includes('disabled={disabled}'));

  assert.equal(t("en", "settings.languageHint"), "Applies immediately.");
  assert.match(t("en", "settings.hint"), /Language applies immediately/);
  assert.match(t("zh", "settings.hint"), /语言会立即生效/);
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes('t("settings.languageHint")'));

  // Chinese reload terminology is unified on 重新加载.
  const i18nSource = await readFile(new URL("./i18n.ts", import.meta.url), "utf8");
  assert.equal(i18nSource.includes("重载"), false, "no mixed 重载/重新加载 terminology remains");

  const css = await stylesText();
  assert.match(ruleBody(css, ".filter-count {"), /border-radius:\s*var\(--radius-pill\);/);
  assert.match(ruleBody(css, ".switch {"), /border-radius:\s*var\(--radius-pill\);/);
  assert.match(ruleBody(css, ".filter-count {"), /background:\s*var\(--accent\);/);
});

test("m-13: the sticky Settings anchor pill nav is removed; feedback surfaces stay styled", async () => {
  const css = await stylesText();
  assert.equal(css.includes(".page-section-nav"), false, "the sticky pill nav that covered content is removed (M-13)");
  assert.match(css, /--shadow-md:\s*0 6px 16px rgba\(15, 23, 42, \.10\);/);
  assert.match(css, /\.alias-count \{/);
  assert.match(css, /\.load-error-state \{/);
  assert.match(css, /\.inline-notice \{/);
  assert.match(css, /\.report-grid \{ display: grid; grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);/);
  assert.match(css, /@media \(max-width: 640px\)[\s\S]*?\.report-grid \{ grid-template-columns: minmax\(0, 1fr\); \}/);
});


test("m-12: Export dialog exports all aliases through a native save dialog with explicit secret-omission copy", async () => {
  const exporter = await source("ExportDialog");
  for (const fragment of [
    'tauriInvoke("export_aliases")',
    "const [busy, setBusy] = useState(false);",
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    "const exportAliases = async () => {",
    'typeof source.path === "string"',
    'typeof source.count === "number"',
    "export.dialogTitle", "export.dialogSubtitle", "export.secretsNote", "export.secretsDetail",
    "export.confirm", "export.exporting", "export.failed",
    "export.doneToastOne", "export.doneToastMany",
    "useToast", "toast.push(", "onClose",
    'from "./Modal"', "<Modal", 'testId="export-dialog"', 'type="button"',
    "disabled={busy}", "aria-busy={busy || undefined}",
  ]) {
    assert.ok(exporter.includes(fragment), `ExportDialog is missing ${fragment}`);
  }
  const commandStart = exporter.indexOf("const exportAliases = async");
  const commandBody = exporter.slice(commandStart, exporter.indexOf("return (", commandStart));
  assert.ok(commandBody.indexOf('tauriInvoke("export_aliases")') > 0);
  assert.ok(commandBody.includes("typeof source.path === \"string\""), "a cancelled dialog returns null and shows no toast");
  const generated = await source("GeneratedFilePanel");
  assert.equal(generated.includes("export_aliases"), false, "Export no longer lives inside the Sync page");
  assert.equal(generated.includes("exportTitle"), false);
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.ok(app.includes("<ExportDialog onClose={() => setExportOpen(false)} />"));
  assert.ok(app.includes("onOpenExport={() => setExportOpen(true)}"));
  assert.match(t("en", "export.secretsNote"), /Secrets are not exported/);
  assert.match(t("zh", "export.secretsNote"), /不会导出/);
  assert.match(t("en", "export.doneToastMany", { count: 3, file: "out.json" }), /Exported 3 aliases to out\.json/);
  assert.match(t("en", "export.doneToastOne", { file: "out.json" }), /Exported 1 alias to/);
  assert.match(t("zh", "export.doneToastMany", { count: 3, file: "out.json" }), /已导出 3 个别名/);
  assert.equal(exporter.includes("export.summary"), false, "the secrets note appears only once in the dialog");
  assert.equal(exporter.includes("fileNameFromPath(source.path)"), true, "toasts show only the exported file name");
  assert.notEqual(t("en", "export.confirm"), t("zh", "export.confirm"));

  const main = await readFile(new URL("../../src-tauri/src/main.rs", import.meta.url), "utf8");
  assert.ok(main.includes("commands::export_aliases"), "export_aliases must be registered");
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  assert.match(commands, /pub fn export_aliases\(window: tauri::Window\)/);
  assert.match(commands, /export_aliases[^]*Database::open_read_only/, "export must not create a missing database");
  assert.match(commands, /transfer::export_json[^]*transfer::export_toml|transfer::export_toml[^]*transfer::export_json/);
});


// ── code-review follow-up findings (F-01..F-10) ───────────────────

test("F-01: working-directory hint explains trimming/tilde expansion and accepts whitespace", async () => {
  assert.equal(isAbsoluteWorkingDirectory("  /tmp/work  ", "posix"), true);
  assert.equal(isAbsoluteWorkingDirectory("  ~/project  ", "posix"), true);
  assert.equal(isAbsoluteWorkingDirectory("relative/dir", "posix"), false);
  assert.match(t("en", "wizard.workingDirectoryHint"), /leading ~ is expanded to your home directory/);
  assert.match(t("zh", "wizard.workingDirectoryHint"), /开头的 ~ 会展开为主目录/);
  assert.match(t("en", "validation.workingDirectory"), /leading ~ is expanded/);
  assert.match(t("zh", "validation.workingDirectory"), /开头的 ~ 会展开/);
  assert.equal(t("en", "wizard.workingDirectoryHint").includes("~user"), false);
  const wizard = await source("AliasWizard");
  assert.ok(wizard.includes('placeholder={cwdPlaceholder(language, platform)}'));
  assert.ok(wizard.includes("wizard.workingDirectoryHint"));
});

test("F-02: import skip list explains relative working directories and filters the duplicate warning", () => {
  const report = normalizeImportReport({
    imported: [],
    skipped: ["rel"],
    warnings: ["relative working directory requires allow_relative_paths: rel"],
  });
  const view = importReportView(report, "en");
  assert.deepEqual(view.entries, [{
    name: "rel",
    reason: "relative working directory requires “Allow relative paths”",
  }]);
  assert.deepEqual(view.warnings, [], "the skipped reason must not be repeated as an independent warning");
  assert.deepEqual(view.counts, { imported: 0, skipped: 1, warnings: 0, unsupported: 0 });
  assert.equal(importReportView(report, "zh").entries[0].reason, "相对工作目录需要启用“允许相对路径”");
  const mixed = normalizeImportReport({
    imported: [],
    skipped: ["rel"],
    warnings: [
      "relative working directory requires allow_relative_paths: rel",
      "sensitive environment variable omitted: API_TOKEN",
    ],
  });
  const mixedView = importReportView(mixed, "en");
  assert.equal(mixedView.counts.warnings, 1);
  assert.deepEqual(mixedView.warnings, ["Sensitive environment variable omitted: API_TOKEN"]);
});

test("F-03: an enabled but unavailable shell has a localized finding and no install action", () => {
  const finding = normalizeDoctorFindings([{
    shell: "powershell5",
    severity: "warning",
    code: "loader_unsupported",
    message: "Shell PowerShell5 未安装，此平台上没有可用的 profile 目标",
    action: "在此平台安装该 Shell，或在 Shell 集成设置中禁用该 Shell",
    detail: "shell PowerShell5 has no profile target on this platform",
  }])[0];
  assert.equal(doctorActionFor(finding), null, "no Install shell integration button when no profile target exists");
  const en = doctorFindingText(finding, "en");
  assert.equal(en.title, "Shell not installed");
  assert.match(en.message ?? "", /not available on this platform/);
  assert.match(en.action ?? "", /Install this shell on this platform, or disable it/);
  assert.doesNotMatch(`${en.title} ${en.message} ${en.action ?? ""}`, /[一-鿿]/);
  const zh = doctorFindingText(finding, "zh");
  assert.equal(zh.title, "Shell 未安装");
  assert.match(zh.action ?? "", /禁用该 Shell/);
  assert.notEqual(doctorActionFor(finding), "install_loader");
});

test("F-05: backend alias save errors are localized and the wizard owns the only alert", async () => {
  assert.equal(aliasSaveErrorMessage("exact alias name already exists: backup-db", "en"), "An alias named “backup-db” already exists.");
  assert.equal(aliasSaveErrorMessage("exact alias name already exists: backup-db", "zh"), "已存在名为“backup-db”的别名。");
  assert.equal(aliasSaveErrorMessage("PowerShell case-fold alias conflict: Foo", "en"), "A PowerShell alias with the same name ignoring case already exists: Foo");
  assert.equal(aliasSaveErrorMessage("alias conflict: alias x01a changed since revision 1 (found 2)", "en"),
    "This alias was changed in another window or by the CLI. Reload the latest version, then apply your changes again.");
  assert.equal(aliasSaveErrorMessage("alias conflict: dup", "zh"),
    "该别名已在其他窗口或通过 CLI 被修改。请重新加载最新版本后再保存。");
  assert.equal(isAliasConflictError("alias conflict: dup"), true);
  assert.equal(isAliasConflictError("exact alias name already exists: dup"), false);
  assert.equal(aliasSaveErrorMessage("invalid alias name", "en"), "The alias name is invalid.");
  assert.equal(aliasSaveErrorMessage("name is reserved", "zh"), "该名称为 PowerShell 保留名称。");
  assert.equal(aliasSaveErrorMessage("working directory must be an absolute path: x", "en"), t("en", "validation.workingDirectory"));
  assert.equal(aliasSaveErrorMessage("something unexpected", "en"), "something unexpected");
  assert.equal(aliasSaveErrorMessage("alias not found", "en"), "The alias no longer exists. It may have been deleted in another window or the CLI.");
  assert.equal(aliasSaveErrorMessage("alias not found", "zh"), "该别名已不存在，可能已在其他窗口或 CLI 中被删除。");
  assert.equal(aliasSaveErrorMessage("lock acquisition timed out", "en"), "The database is busy. Try saving again.");
  assert.equal(aliasSaveErrorMessage("lock acquisition timed out", "zh"), "数据库正忙，请重试保存。");
  for (const raw of ["exact alias name already exists: a", "PowerShell case-fold alias conflict: a", "alias conflict: a", "invalid alias name", "name is reserved"]) {
    assert.notEqual(aliasSaveErrorMessage(raw, "en"), aliasSaveErrorMessage(raw, "zh"), raw);
  }

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  const saveStart = aliases.indexOf("const saveAlias = async");
  const saveBody = aliases.slice(saveStart, aliases.indexOf("const toggleEnabled", saveStart));
  const catchIndex = saveBody.indexOf("} catch (reason) {");
  assert.ok(catchIndex > 0);
  const catchBody = saveBody.slice(catchIndex);
  assert.equal(catchBody.includes("setError("), false,
    "the page-level alert must not duplicate the wizard's save error");
  assert.ok(catchBody.includes("return { error: message, preflight: null };"));
  assert.ok(aliases.includes("{error && !loadFailed && ("));
  assert.equal(aliases.includes("{error && !wizard"), false,
    "row errors must stay visible while the wizard is open; save errors never reach the page alert");
  assert.ok(aliases.includes("setError(null); setSyncAutoSync(null); setWizard({ mode: \"create\" })"));
  assert.ok(aliases.includes("setError(null); setSyncAutoSync(null); setWizard({ mode: \"edit\", alias })"));

  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const [error, setError] = useState<LocalizedMessage | null>(null);",
    "aliasSaveErrorMessage(result.error, lang)",
    "{t(\"wizard.unableToSave\", { error: error.render(language, t) })}",
    "errorSummaryRef",
    'data-testid="wizard-error-summary"',
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard is missing ${fragment}`);
  }
  assert.equal(wizard.includes("setError(result.error)"), false, "raw backend error text must be mapped/localized");
});

test("F-07: warning count pluralizes one warning and keeps skipped/unsupported readable", () => {
  assert.equal(warningCountLabel(0, "en"), "0 warnings");
  assert.equal(warningCountLabel(1, "en"), "1 warning");
  assert.equal(warningCountLabel(2, "en"), "2 warnings");
  assert.equal(warningCountLabel(1, "zh"), "1 个警告");
  assert.equal(warningCountLabel(2, "zh"), "2 个警告");
  assert.equal(
    t("en", "import.summary", { status: "", imported: 1, skipped: 1, warnings: warningCountLabel(1, "en"), unsupported: 1 }),
    " 1 to import, 1 skipped, 1 warning, 1 unsupported.",
  );
  assert.equal(
    t("zh", "import.summaryComplete", { status: "", imported: 1, skipped: 1, warnings: warningCountLabel(1, "zh"), unsupported: 1 }),
    " 已导入 1 个，跳过 1 个，1 个警告，不支持 1 个。",
  );
});

test("F-08: preview failures use the preview prefix and inputs link the inline error", async () => {
  assert.equal(t("en", "shellSetup.previewFailed", { error: "x" }), "Preview failed: x");
  assert.equal(t("zh", "shellSetup.previewFailed", { error: "x" }), "预览失败：x");
  assert.notEqual(t("en", "shellSetup.previewFailed", { error: "x" }), t("en", "shellSetup.applyFailed", { error: "x" }));
  const panel = await source("ShellSettingsPanel");
  assert.equal((panel.match(/aria-describedby=\{editorError \? `shell-editor-error-\$\{status\.shell\}` : undefined\}/g) || []).length, 2);
  assert.ok(panel.includes("id={`shell-editor-error-${status.shell}`}"));
  assert.ok(panel.indexOf("id={`shell-editor-error-${status.shell}`}") > panel.indexOf("name={`shell-${status.shell}-profile`}"));
});

test("F-09/F-10: open-folder errors are localized with the path and the recovery card is a labelled group", async () => {
  const raw = "open_config_dir_failed: /home/user/.config/alias-manager: xdg-open: not found";
  assert.equal(openConfigDirErrorMessage(raw, "en"), "Could not open the config folder. Open this path manually: /home/user/.config/alias-manager");
  assert.equal(openConfigDirErrorMessage(raw, "zh"), "无法打开配置目录。请手动打开此路径：/home/user/.config/alias-manager");
  assert.equal(openConfigDirErrorMessage("other failure", "en"), "other failure");
  assert.match(t("zh", "aliases.openConfigDirFailed", { path: "/cfg" }), /\/cfg/);

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  const handlerStart = aliases.indexOf("const openConfigDir = async () => {");
  const handler = aliases.slice(handlerStart, aliases.indexOf("const filtered =", handlerStart));
  assert.ok(handler.includes('await tauriInvoke("open_config_dir")'));
  assert.ok(handler.includes("openConfigDirErrorMessage(reason, lang)"));
  assert.ok(handler.includes("setConfigDirError(localized("));
  assert.equal(aliases.includes('tauriInvoke("open_config_dir").catch(() => undefined)'), false);
  assert.ok(aliases.includes('data-testid="open-config-dir-error"'));
  assert.ok(aliases.includes("{configDirError && ("));
  const cardStart = aliases.indexOf('data-testid="aliases-load-error-state"');
  const cardTag = aliases.slice(aliases.lastIndexOf("<div", cardStart), aliases.indexOf(">", cardStart));
  assert.ok(cardTag.includes('role="group"'));
  assert.ok(cardTag.includes('aria-labelledby="aliases-load-error-title"'));
  assert.equal(cardTag.includes('role="alert"'), false);
  assert.ok(aliases.includes('id="aliases-load-error-title"'));
  const alertMatches = aliases.match(/role="alert"/g) || [];
  assert.ok(alertMatches.length >= 1, "the load error alert remains the live region");
  assert.ok(aliases.includes("setError(null); setLoadErrorDetail(null); setConfigDirError(null); refresh();"));
});


// ── second-round review findings R2-1..R2-4 ───────────────────────

test("R2-1: page-level row errors stay visible while the alias wizard is open", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliasesEnd = app.indexOf("export function PlaceholderPage", aliasesStart);
  const aliases = app.slice(aliasesStart, aliasesEnd);
  assert.equal(aliases.includes("{error && !wizard"), false,
    "row-action failures must not be suppressed by the open wizard");
  const pageAlertGuard = "{error && !loadFailed && (";
  assert.ok(aliases.includes(pageAlertGuard));
  const alertStart = aliases.indexOf(pageAlertGuard);
  const alert = aliases.slice(alertStart, aliases.indexOf("</p>", alertStart));
  assert.ok(alert.includes('ref={errorRef}'));
  assert.ok(alert.includes('role="alert"'));
  assert.ok(alert.includes('data-testid="aliases-error"'));
  assert.ok(alert.includes("{error.render(language, t)}"));
  // The wizard still owns save errors: saveAlias never writes the page error.
  const saveStart = aliases.indexOf("const saveAlias = async");
  const saveBody = aliases.slice(saveStart, aliases.indexOf("const toggleEnabled", saveStart));
  const catchBody = saveBody.slice(saveBody.indexOf("} catch (reason) {"));
  assert.equal(catchBody.includes("setError("), false);
  // Row-action errors still localize and focus the shared alert.
  const deleteStart = aliases.indexOf("const executeDelete = async");
  const deleteBody = aliases.slice(deleteStart, aliases.indexOf("const requestDelete", deleteStart));
  assert.ok(deleteBody.includes("showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)))"));
  const toggleStart = aliases.indexOf("const toggleEnabled = async");
  const toggleBody = aliases.slice(toggleStart, aliases.indexOf("const openConfigDir", toggleStart));
  assert.ok(toggleBody.includes("showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)))"));
  assert.ok(aliases.includes("alert.focus({ preventScroll: true })"));
});

test("R2-2: GUI enable/disable uses a flag-only command matching CLI/TUI and legacy records stay manageable", async () => {
  assert.deepEqual(setAliasEnabledArgs("id-1", false), { id: "id-1", enabled: false });
  assert.deepEqual(setAliasEnabledArgs("id-2", true), { id: "id-2", enabled: true });
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const toggleStart = app.indexOf("const toggleEnabled = async");
  const toggleBody = app.slice(toggleStart, app.indexOf("const openConfigDir", toggleStart));
  assert.ok(toggleBody.includes('tauriInvoke("set_alias_enabled", setAliasEnabledArgs(alias.id, !alias.enabled))'));
  assert.equal(toggleBody.includes('tauriInvoke("update_alias"'), false);
  assert.equal(app.includes("toggleAliasEnabled"), false, "App no longer rewrites the whole record to toggle");

  const main = await readFile(new URL("../../src-tauri/src/main.rs", import.meta.url), "utf8");
  assert.ok(main.includes("commands::set_alias_enabled"), "set_alias_enabled must be registered");
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  assert.match(commands, /pub fn set_alias_enabled\(id: String, enabled: bool\) -> Result<SaveAliasResult, String>/);
  const commandStart = commands.indexOf("pub fn set_alias_enabled(");
  const commandBody = commands.slice(commandStart, commands.indexOf("pub fn delete_alias(", commandStart));
  assert.ok(commandBody.includes(".set_enabled_checked(&alias, enabled, alias.revision)"));
  assert.equal(commandBody.includes("normalize_alias_working_directory"), false,
    "toggling does not revalidate a legacy relative working directory");
  assert.match(commands, /set_alias_enabled_toggles_legacy_relative_working_directory/);
});

test("R2-3: only Unix launchers have their exit status treated as failure", async () => {
  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  const start = commands.indexOf("fn check_launcher_status(");
  assert.ok(start > 0);
  const body = commands.slice(start, commands.indexOf("\n}\n", start));
  assert.match(body, /#\[cfg\(windows\)\][\s\S]*?let _ = child;\s*Ok\(\(\)\)/);
  assert.match(body, /#\[cfg\(unix\)\][\s\S]*?Ok\(Some\(status\)\) if !status\.success\(\) => return Err\(status\)/);
  assert.ok(commands.includes("fn launcher_status_polling_matches_platform_expectations()"));
  assert.ok(commands.includes("explorer.exe opens the folder and commonly exits with status 1"));
});

test("R2-4: prefixed core error strings localize and POSIX does not accept backslash tilde paths", () => {
  assert.equal(aliasSaveErrorMessage("alias not found: backup-db", "en"), "The alias no longer exists. It may have been deleted in another window or the CLI.");
  assert.equal(aliasSaveErrorMessage("alias not found: backup-db", "zh"), "该别名已不存在，可能已在其他窗口或 CLI 中被删除。");
  assert.equal(
    aliasSaveErrorMessage("invalid alias record: working directory must be an absolute path (enable runtime.allow_relative_paths to allow relative paths): relative/dir", "en"),
    t("en", "validation.workingDirectory"),
  );
  assert.equal(
    aliasSaveErrorMessage("invalid alias record: working directory must be an absolute path; ~ could not be expanded and ~user is not supported: ~other/x", "zh"),
    t("zh", "validation.workingDirectory"),
  );
  assert.equal(isAbsoluteWorkingDirectory("~\\project", "posix"), false,
    "a backslash-tilde home path is a Windows form, not absolute on POSIX");
  assert.equal(isAbsoluteWorkingDirectory("~\\project", "windows"), true);
  assert.equal(isAbsoluteWorkingDirectory("~/project", "posix"), true);
  assert.equal(isAbsoluteWorkingDirectory("~/project", "windows"), true);
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "~\\project" }, "en", { platform: "posix", allowRelativePaths: true }).length, 1);
  assert.equal(aliasDraftIssues({ ...baseAlias(), working_directory: "~\\project" }, "en", { platform: "posix" }).length, 1);
  assert.deepEqual(aliasDraftIssues({ ...baseAlias(), working_directory: "~\\project" }, "en", { platform: "windows" }), []);
});

test("F2-07: new aliases default to shells enabled in shell integration", async () => {
  const statuses = normalizeShellStatuses([
    { shell: "bash", detected: true, enabled: false, loader_status: "missing", source: "path", wsl: false },
    { shell: "zsh", detected: true, enabled: true, loader_status: "installed", source: "path", wsl: false },
    { shell: "powershell7", detected: true, enabled: true, loader_status: "installed", source: "path", wsl: false },
  ]);
  assert.deepEqual(defaultAliasShells(statuses), ["zsh", "powershell7"]);
  assert.deepEqual(defaultAliasShells([]), [], "no statuses means no pre-checked shell");
  assert.deepEqual(defaultAliasShells([statuses[0]]), [], "a disabled Bash is never checked by default");

  // Regression (review of F2-07): the dirty snapshot must be built from the
  // same default-shell draft as the form state. Previously initialSnapshot used
  // emptyAliasDraft() (shells: ["bash"]) while the form defaulted to enabled
  // shells, so an untouched new-alias dialog was dirty and Cancel/Esc/X popped
  // the "Discard changes?" confirmation.
  const snapshot = (draft: ReturnType<typeof defaultNewAliasDraft>) =>
    JSON.stringify(finalizeAliasDraft(draft));
  const fresh = defaultNewAliasDraft(statuses);
  assert.deepEqual(fresh.shells, ["zsh", "powershell7"]);
  assert.deepEqual(defaultNewAliasDraft([]).shells, [], "no statuses means an empty default selection");
  assert.notEqual(
    snapshot(emptyAliasDraft()),
    snapshot(fresh),
    "the old emptyAliasDraft() snapshot differs from the enabled-shell draft",
  );
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "initial ?? defaultNewAliasDraft(initialShellStatuses)",
    "const shellsTouchedRef = useRef(false);",
    "shellsTouchedRef.current = true;",
    "const adoptDefaultShells = (normalized: ShellStatus[]) => {",
    "const defaults = defaultNewAliasDraft(normalized);",
    "initialSnapshot.current = draftSnapshot(defaults);",
    "setDraft((current) => ({ ...current, shells: defaults.shells }));",
    "if (initial || shellsTouchedRef.current) return;",
    "adoptDefaultShells(normalized);",
  ]) {
    assert.ok(wizard.includes(fragment), `F2-07: AliasWizard is missing ${fragment}`);
  }
  const snapshotStart = wizard.indexOf("const initialSnapshot = useRef<string>");
  const snapshotInit = wizard.slice(snapshotStart, wizard.indexOf("));", snapshotStart));
  assert.ok(
    snapshotInit.includes("defaultNewAliasDraft(initialShellStatuses)"),
    "initialSnapshot must use the same default-shell initializer as the draft state",
  );
  assert.equal(
    snapshotInit.includes("emptyAliasDraft()"),
    false,
    "initialSnapshot must not fall back to emptyAliasDraft(), which marks a fresh dialog dirty",
  );
});

test("F2-08: blocked preflight names shells, Enable action and checkbox aria wiring", async () => {
  const wizard = await source("AliasWizard");
  for (const fragment of [
    't("preflight.enableShellAction", {',
    "disabledPreflightShells.map((shell) => shellLabel(shell, language)).join(\", \")",
    "aria-label={shellLabel(shell, language)}",
    "aria-describedby={status ? `alias-shell-${shell}-status` : undefined}",
    "id={`alias-shell-${shell}-status`}",
  ]) {
    assert.ok(wizard.includes(fragment), `F2-08: AliasWizard is missing ${fragment}`);
  }
  assert.equal(t("en", "preflight.enableShellAction", { shell: "Bash" }), "Enable Bash");
  assert.equal(t("zh", "preflight.enableShellAction", { shell: "Bash" }), "启用 Bash");
  const inputStart = wizard.indexOf('name="alias-shells"');
  const input = wizard.slice(wizard.lastIndexOf("<input", inputStart), wizard.indexOf("/>", inputStart));
  assert.ok(input.includes("aria-label={shellLabel(shell, language)}"));
  assert.equal(/shellOptionStateLabel/.test(input), false,
    "integration status must not be part of the checkbox accessible name");
});

test("F2-06: setup result copy/title/reload reflect zero-sync and Done step", async () => {
  const content = {
    shell: "zsh",
    enabled: true,
    executable: "/bin/zsh",
    loader_changed: true,
    loader_installed: true,
    loader_error: null,
    loader_error_code: null,
    sync: { revision: 1, failed: false, results: [] },
    sync_error: null,
    warnings: [],
    reload_command: "source '/cfg/generated/zsh.sh'",
  };
  const zero = normalizeShellSetupOutcome(content);
  assert.equal(setupOutcomeHasSyncResults(zero), false);
  assert.equal(setupOutcomeShowsReload(zero), false, "F2-06: no reload command when 0 shells synced");
  const lines = shellSetupOutcomeLines(zero, "en").join("\n");
  assert.match(lines, /nothing to sync/i);
  assert.equal(/Reload this terminal/.test(lines), false);
  assert.match(shellSetupOutcomeLines(zero, "zh").join("\n"), /尚无别名/);
  const synced = normalizeShellSetupOutcome({
    ...content,
    sync: { revision: 2, failed: false, results: [{ shell: "zsh", status: "ok" }] },
  });
  assert.equal(setupOutcomeHasSyncResults(synced), true);
  assert.equal(setupOutcomeShowsReload(synced), true);
  assert.match(shellSetupOutcomeLines(synced, "en").join("\n"), /Reload this terminal/);
  const failed = normalizeShellSetupOutcome({ ...content, loader_error: "malformed", loader_error_code: "loader_unsafe" });
  assert.equal(setupOutcomeShowsReload(failed), false);

  const wizard = await source("ShellSetupWizard");
  assert.ok(wizard.includes('step === "result" ? t("shellSetup.firstRunDoneTitle") : t("shellSetup.firstRunTitle")'));
  assert.ok(wizard.includes("setupOutcomeShowsReload(outcome)"));
  assert.ok(wizard.includes('t("shellSetup.resultSyncNone")'));
  const banner = await source("ShellStartupBanner");
  assert.ok(banner.includes("setupOutcomeShowsReload(outcome)"));
  assert.ok(banner.includes('t("shellSetup.resultSyncNone")'));
  assert.equal(t("en", "shellSetup.firstRunDoneTitle"), "Setup complete");
  assert.equal(t("zh", "shellSetup.firstRunDoneTitle"), "设置完成");
  const css = await stylesText();
  assert.match(ruleBody(css, ".shell-setup-wizard .modal-body {"), /padding-bottom:\s*var\(--space-8\);/);
});

test("F2-05: purge acknowledgement is in the fixed modal footer above Confirm", async () => {
  const uninstall = await source("UninstallPanel");
  const footer = uninstall.indexOf("<ModalFooter>");
  const check = uninstall.indexOf('name="uninstall-purge-acknowledge"');
  const confirm = uninstall.indexOf('className="btn-danger btn-danger-solid"');
  assert.ok(footer > 0 && check > footer && check < confirm,
    "F2-05: purge checkbox lives in ModalFooter before the confirm button");
  assert.equal(uninstall.includes('{impact && !impact.canApply ? ('), false);
  const css = await stylesText();
  assert.match(ruleBody(css, ".modal-footer .purge-confirm-check {"), /flex:\s*1 1 100%;/);
  assert.match(ruleBody(css, ".modal-footer .purge-confirm-check {"), /margin:\s*0;/);
});

test("F2-09/F2-10/F2-14/F2-17: fuzzy copy, picking status, single language notice and override hint", async () => {
  assert.equal(t("en", "aliases.fuzzyHint"), "Ignores case; matches characters in order (subsequence).");
  assert.equal(t("zh", "aliases.fuzzyHint"), "忽略大小写；按顺序匹配字符（子序列）。");
  assert.equal(/typo/i.test(t("en", "aliases.fuzzyHint")), false);
  assert.equal(t("en", "import.picking"), "Waiting for file selection…");
  assert.equal(t("zh", "import.picking"), "等待选择文件…");
  assert.equal(t("en", "import.picking").includes("Reading"), false);

  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.equal(app.includes('data-testid="language-deferred-notice"'), false,
    "F2-14: only the Settings save-bar notice is shown");
  const settings = await source("SettingsPanel");
  assert.equal((settings.match(/settings\.externalLanguagePending/g) ?? []).length, 1);
  assert.ok(settings.includes('data-testid="settings-language-pending"'));

  const shellPanel = await source("ShellSettingsPanel");
  assert.ok(shellPanel.includes('t("shellSetup.overrideOldProfileKept")'));
  assert.ok(shellPanel.includes('data-testid="shell-override-old-profile-note"'));
  assert.ok(shellPanel.includes("const replacesProfile = Boolean(override.clearProfile)"));
  assert.ok(shellPanel.includes('typedProfile.length > 0 && typedProfile !== (status.loader_target ?? "")'));
  assert.ok(shellPanel.includes("{replacesProfile && ("));
  assert.match(t("en", "shellSetup.overrideOldProfileKept"), /uninstall/i);
  assert.match(t("zh", "shellSetup.overrideOldProfileKept"), /卸载/);
  assert.doesNotMatch(t("en", "shellSetup.overrideOldProfileKept"), /clean it via Doctor/i,
    "Doctor only diagnoses/suggests; the note must not claim it cleans the block");
  assert.match(t("en", "shellSetup.overrideOldProfileKept"), /Doctor reports it/);
  assert.match(t("zh", "shellSetup.overrideOldProfileKept"), /诊断页会在旧位置/);
  assert.match(t("en", "doctor.code.legacy_loader_block.action"), /GUI Settings > Danger zone/);
  assert.match(t("zh", "doctor.code.legacy_loader_block.action"), /危险区域/);
});

test("F2-15: clicking the current page navigation refreshes shared data", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  const start = app.indexOf("const navigate = (id: Page) => {");
  const body = app.slice(start, app.indexOf("};", start));
  assert.ok(body.indexOf("refreshSharedData();") > 0);
  assert.ok(body.indexOf("scheduleShellStateRefresh();") > 0);
  assert.ok(body.indexOf("refreshSharedData();") < body.indexOf("setPage(id);"));
  assert.ok(body.includes("focusPageHeading.current = id !== page;"),
    "focus still moves to the heading only when the page actually changes");
});

test("F2-04 review: GUI uninstall reports post-apply config failures as completed with errors", async () => {
  const result = normalizeUninstallConfirm({
    errors: [{
      code: "config_update_failed",
      shell: null,
      path: "/cfg/config.toml",
      detail: "target is read-only: /cfg/config.toml",
    }],
  });
  assert.equal(result.errors.length, 1);
  assert.deepEqual(normalizeUninstallConfirm(["legacy success string"]), { errors: [] },
    "legacy Vec<String> replies stay a clean result");
  assert.deepEqual(normalizeUninstallConfirm(null), { errors: [] });

  const en = uninstallIssueText(result.errors[0], "en");
  assert.match(en, /config\.toml could not be updated/);
  assert.match(en, /target is read-only/);
  assert.doesNotMatch(en, /config_update_failed/, "the raw code is not shown as an English sentence");
  const zh = uninstallIssueText(result.errors[0], "zh");
  assert.match(zh, /无法更新 config\.toml/);
  assert.doesNotMatch(zh, /could not be updated/);
  assert.equal(t("en", "uninstall.partialHeadingOne", { count: 1 }), "Uninstall completed with 1 error:");
  assert.equal(t("en", "uninstall.partialHeadingMany", { count: 2 }), "Uninstall completed with 2 errors:");
  assert.equal(t("zh", "uninstall.partialHeadingOne", { count: 1 }), "卸载完成，但有 1 个错误：");
  assert.equal(t("zh", "uninstall.partialHeadingMany", { count: 2 }), "卸载完成，但有 2 个错误：");

  // Legacy formatted command errors are localized too, never rendered raw.
  const legacyError = "uninstall failed (config_update_failed): target is read-only: /cfg/config.toml";
  assert.match(uninstallErrorMessage(legacyError, "en"), /config\.toml could not be updated/);
  assert.match(uninstallErrorMessage(legacyError, "zh"), /无法更新 config\.toml/);
  assert.doesNotMatch(uninstallErrorMessage(legacyError, "zh"), /uninstall failed/);

  const panel = await source("UninstallPanel");
  for (const fragment of [
    'normalizeUninstallConfirm(await tauriInvoke("uninstall_confirm", { purge }))',
    "setPostErrors(result.errors);",
    "setPostErrors([]);",
    "setStage(\"done\");",
    "onUninstalled?.();",
    'data-testid="uninstall-partial-errors"',
    'postErrors.length === 1 ? "uninstall.partialHeadingOne" : "uninstall.partialHeadingMany"',
    "postErrors.map((issue, index) => (",
    "uninstallIssueText(issue, language)",
  ]) {
    assert.ok(panel.includes(fragment), `F2-04: UninstallPanel is missing ${fragment}`);
  }
  // The partial result must still call onUninstalled after the confirm command.
  const confirmStart = panel.indexOf("const confirm = async");
  const confirmBody = panel.slice(confirmStart, panel.indexOf("const retainedData", confirmStart));
  assert.ok(
    confirmBody.indexOf('tauriInvoke("uninstall_confirm", { purge })') < confirmBody.indexOf("onUninstalled?.()"),
    "onUninstalled runs after a partial (completed-with-errors) confirm too",
  );
  assert.equal(confirmBody.includes("return Err"), false);

  const commands = await readFile(new URL("../../src-tauri/src/commands.rs", import.meta.url), "utf8");
  for (const fragment of [
    "pub struct UninstallConfirmDto",
    "pub errors: Vec<UninstallIssueDto>",
    "pub fn uninstall_confirm(purge: bool) -> Result<UninstallConfirmDto, String>",
    "Ok(UninstallConfirmDto {",
    "errors: report.errors.iter().map(uninstall_issue_dto).collect()",
  ]) {
    assert.ok(commands.includes(fragment), `F2-04: commands.rs is missing ${fragment}`);
  }
  assert.equal(commands.includes("uninstall failed ({}): {}"), false,
    "post-apply errors are no longer collapsed into an English Err string");
});

test("F2-06/F2-07 review: Done-step copy and unused UI leftovers", async () => {
  const wizard = await source("ShellSetupWizard");
  for (const fragment of [
    'step === "result" ? t("shellSetup.firstRunDoneIntro") : t("shellSetup.firstRunIntro")',
    'const hasSyncedShells = outcomes.some((outcome) => setupOutcomeHasSyncResults(outcome));',
    'firstRun ? t("shellSetup.resultSummaryTitle") : t("shellSetup.resultDone")',
    'hasSyncedShells ? t("shellSetup.resultDoneBody") : t("shellSetup.resultDoneBodyEmpty")',
  ]) {
    assert.ok(wizard.includes(fragment), `F2-06: ShellSetupWizard is missing ${fragment}`);
  }
  assert.notEqual(t("en", "shellSetup.firstRunDoneIntro"), t("en", "shellSetup.firstRunIntro"));
  assert.notEqual(t("zh", "shellSetup.firstRunDoneIntro"), t("zh", "shellSetup.firstRunIntro"));
  assert.notEqual(t("en", "shellSetup.resultDoneBodyEmpty"), t("en", "shellSetup.resultDoneBody"));
  assert.match(t("en", "shellSetup.resultDoneBodyEmpty"), /first alias/i);
  assert.match(t("zh", "shellSetup.resultDoneBodyEmpty"), /第一个别名/);
  assert.notEqual(t("en", "shellSetup.resultSummaryTitle"), t("en", "shellSetup.firstRunDoneTitle"),
    "first-run Done body heading must not duplicate the header title");

  // Unused `failed` locals and the dead preflight.noShellEnabled key are gone.
  assert.equal(wizard.includes("const failed = setupOutcomeFailed(outcome);"), false);
  const banner = await source("ShellStartupBanner");
  assert.equal(banner.includes("const failed = setupOutcomeFailed(outcome);"), false);
  const i18n = await readFile(new URL("./i18n.ts", import.meta.url), "utf8");
  assert.equal(i18n.includes('"preflight.noShellEnabled"'), false);
});
