import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  DEFAULT_LANGUAGE,
  LANGUAGES,
  htmlLang,
  isLanguage,
  normalizeLanguage,
  t,
  translationIssues,
  translationKeys,
  untranslatedKeys,
} from "./i18n.ts";
import {
  decideExternalLanguage,
  findingCountLabel,
  normalizeSettings,
  pickedImportErrorMessage,
  resultCountLabel,
  shellCountLabel,
  shouldAdoptExternalSettings,
} from "./lib.ts";

test("English is the default language and unknown values fall back to it", () => {
  assert.equal(DEFAULT_LANGUAGE, "en");
  assert.equal(normalizeLanguage(undefined), "en");
  assert.equal(normalizeLanguage("fr"), "en");
  assert.equal(normalizeLanguage(""), "en");
  assert.equal(normalizeLanguage("zh"), "zh");
  assert.equal(isLanguage("zh"), true);
  assert.equal(isLanguage("EN"), false);
  assert.equal(htmlLang("zh"), "zh-CN");
  assert.equal(htmlLang("en"), "en");
});

test("both dictionaries define every key with non-empty copy", () => {
  assert.deepEqual(translationIssues(), []);
  assert.ok(translationKeys().length > 100, "dictionary should cover the whole GUI");
});

test("no key is accidentally left untranslated", () => {
  assert.deepEqual(untranslatedKeys(), []);
});

test("the language selector offers Chinese and English", () => {
  assert.deepEqual(LANGUAGES.map((option) => option.value), ["zh", "en"]);
  assert.equal(t("zh", LANGUAGES[0].labelKey), "中文");
  assert.equal(t("en", LANGUAGES[1].labelKey), "English");
});

test("native import picker errors are localized in English and Chinese", () => {
  assert.equal(pickedImportErrorMessage("import_invalid_file:notes.txt", "en"), "Choose a .json or .toml file. Selected: notes.txt");
  assert.equal(pickedImportErrorMessage("import_invalid_file:notes.txt", "zh"), "请选择 .json 或 .toml 文件。所选文件：notes.txt");
  assert.match(pickedImportErrorMessage("import_too_large:big.json", "en"), /16 MiB/);
  assert.match(pickedImportErrorMessage("import_too_large:big.json", "en"), /big\.json/);
  assert.match(pickedImportErrorMessage("import_too_large:big.json", "zh"), /16 MiB/);
  assert.match(pickedImportErrorMessage("import_unreadable:bad.json: invalid UTF-8", "en"), /UTF-8/);
  assert.match(pickedImportErrorMessage("import_unreadable:bad.json: invalid UTF-8", "en"), /bad\.json/);
  assert.match(pickedImportErrorMessage("import_unreadable:bad.json: invalid UTF-8", "zh"), /UTF-8/);
  assert.doesNotMatch(
    pickedImportErrorMessage(String.raw`import_unreadable:/home/private/bad.json: nope`, "en"),
    /private|\/home/,
    "only the basename survives, never the path",
  );
  assert.notEqual(t("en", "import.tooLarge"), t("zh", "import.tooLarge"));
  assert.notEqual(t("en", "import.unreadable"), t("zh", "import.unreadable"));
  assert.notEqual(
    pickedImportErrorMessage("import_too_large:big.json", "en"),
    pickedImportErrorMessage("import_too_large:big.json", "zh"),
  );
});

test("representative GUI strings switch with the selected language", () => {
  assert.equal(t("zh", "nav.aliases"), "别名");
  assert.equal(t("en", "nav.aliases"), "Aliases");
  assert.equal(t("zh", "aliases.title"), "别名");
  assert.equal(t("en", "aliases.title"), "Aliases");
  assert.equal(t("zh", "doctor.title"), "诊断");
  assert.equal(t("en", "doctor.title"), "Doctor");
  assert.equal(t("zh", "settings.save"), "保存设置");
  assert.equal(t("en", "settings.save"), "Save settings");
  assert.equal(t("zh", "table.confirmDelete"), "确认删除");
  assert.equal(t("en", "table.confirmDelete"), "Confirm delete");
  assert.equal(t("zh", "uninstall.confirmUninstall"), "确认卸载");
  assert.equal(t("en", "uninstall.confirmUninstall"), "Confirm uninstall");
  assert.equal(t("zh", "doctor.code.stale.title"), "生成文件已过期");
  assert.equal(t("en", "doctor.code.stale.title"), "Generated file out of date");
});

test("explanations for reload, target types, doctor, and the config directory exist in both languages", () => {
  for (const language of ["zh", "en"] as const) {
    for (const key of [
      "generated.reloadExplanation",
      "generated.reloadHover",
      "generated.reloadExplanationPowerShell",
      "generated.reloadExplanationPosix",
      "generated.reloadTitlePowerShell",
      "generated.reloadTitlePosix",
      "generated.reloadRequired",
      "generated.loaderMissing",
      "generated.missingFile",
      "generated.permissionFile",
      "wizard.targetTypeHint",
      "wizard.targetWhitespaceScript",
      "wizard.targetWhitespaceNative",
      "doctor.purpose",
      "doctor.purposeHover",
      "doctor.actionSync",
      "doctor.actionInstallLoader",
      "doctor.reloadAfterSync",
      "doctor.reloadAfterInstall",
      "settings.configDirHintBefore",
      "settings.configDirHintAfter",
      "settings.configDirExample",
      "settings.copyExample",
      "wizard.argvPreview",
      "wizard.argvUserArgs",
      "sync.error.permission",
      "sync.error.missing",
      "sync.error.io",
      "sync.error.config",
      "sync.error.database",
      "sync.error.locked",
      "sync.error.unsafe",
      "sync.error.failed",
      "sync.error.render",
      "loader.error.permission",
      "loader.error.missing",
      "loader.error.io",
      "loader.error.unreadable",
      "loader.error.unsafe",
      "loader.error.unsupported",
      "loader.error.config",
      "loader.error.sharedPath",
      "loader.error.failed",
      "doctor.code.loader_unreadable.title",
      "doctor.code.loader_unreadable.message",
      "doctor.code.loader_unreadable.action",
      "doctor.code.loader_permission.title",
      "doctor.code.loader_io.title",
      "doctor.code.loader_unsafe.title",
      "doctor.code.config_invalid.title",
      "doctor.code.loader_shared_path.title",
      "generated.loaderError",
      "doctor.installAlreadyPresent",
      "doctor.installIncomplete",
    ] as const) {
      assert.ok(t(language, key).trim().length > 0, `${language}:${key} is empty`);
    }
  }
  assert.match(t("en", "generated.reloadExplanation"), /New shells/);
  assert.match(t("en", "generated.reloadExplanation"), /does not modify the database/);
  assert.match(t("zh", "generated.reloadExplanation"), /新 Shell/);
  assert.match(t("zh", "generated.reloadExplanation"), /不会修改数据库/);
  assert.match(t("en", "generated.reloadExplanationPowerShell"), /dot-source operator/);
  assert.match(t("zh", "generated.reloadExplanationPowerShell"), /点源/);
  assert.match(t("en", "doctor.purpose"), /does not repair anything automatically/);
  assert.match(t("zh", "doctor.purpose"), /不会自动修复/);
});

test("interpolation replaces named placeholders without touching literal braces", () => {
  assert.equal(t("en", "table.editAria", { name: "gs" }), "Edit gs");
  assert.equal(t("zh", "table.editAria", { name: "gs" }), "编辑 gs");
  assert.equal(t("en", "aliases.resultLimit", { limit: 200 }), "Showing first 200 results. Refine your search to see more.");
  assert.equal(t("zh", "aliases.resultLimit", { limit: 200 }), "仅显示前 200 条结果。请缩小搜索范围以查看更多。");
  assert.equal(t("en", "table.editAria"), "Edit {name}", "missing params leave the placeholder visible");
  assert.match(t("en", "wizard.fixedArgsHint"), /\{\{args\}\}/);
  assert.match(t("zh", "wizard.fixedArgsHint"), /\{\{args\}\}/);
  assert.match(t("en", "wizard.fixedArgsHint"), /\{\{\{\{args\}\}\}\}/);
  // Doubled braces are literal even when the caller passes an `args` param.
  assert.equal(t("en", "wizard.fixedArgsHint", { args: "X" }), t("en", "wizard.fixedArgsHint"));
  assert.equal(t("zh", "wizard.fixedArgsHint", { args: "X", name: "Y" }), t("zh", "wizard.fixedArgsHint"));
});

test("App loads the persisted language at startup and keeps English on failure", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /DEFAULT_LANGUAGE/);
  assert.match(app, /tauriInvoke\("config_get"\)/);
  assert.match(app, /normalizeSettings\(value as Settings\)\.language/);
  assert.match(app, /document\.documentElement\.lang = htmlLang\(language\)/);
  assert.match(app, /I18nContext\.Provider/);
  assert.match(app, /\.catch\(\(\) => undefined\)/);
});

test("external language changes are re-read on focus and visibility without clobbering a dirty draft", async () => {
  const app = await readFile(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /window\.addEventListener\("focus", onFocus\)/);
  assert.match(app, /document\.addEventListener\("visibilitychange", onVisibilityChange\)/);
  assert.match(app, /document\.visibilityState === "visible"/);
  assert.match(app, /window\.removeEventListener\("focus", onFocus\)/);
  assert.match(app, /document\.removeEventListener\("visibilitychange", onVisibilityChange\)/);
  const refreshStart = app.indexOf("const refreshSharedConfig = useCallback");
  assert.ok(refreshStart >= 0, "App should define the shared config refresh callback");
  const refreshEnd = app.indexOf("useEffect", refreshStart);
  const refresh = app.slice(refreshStart, refreshEnd);
  assert.match(refresh, /tauriInvoke\("config_get"\)/);
  assert.match(refresh, /decideExternalLanguage\(/);
  assert.match(refresh, /settingsDirtyRef\.current/);
  assert.match(refresh, /baselineLanguageRef\.current/);
  assert.doesNotMatch(refresh, /value\.language !== languageRef\.current/);
  assert.match(refresh, /if \(decision === "ignore"\)/);
  assert.match(refresh, /if \(decision === "defer"\)/);
  assert.match(refresh, /deferredExternalConfigRef\.current = true/);
  assert.ok(
    refresh.indexOf("decideExternalLanguage(") < refresh.indexOf("setLanguage(value.language)"),
    "the dirty/baseline guard must run before applying an external language",
  );
  assert.match(refresh, /setPendingExternalLanguage\(value\.language\)/);
  assert.match(refresh, /setExternalSettings\(value\)/);
  assert.match(refresh, /setExternalRefreshToken\(/);
  assert.match(refresh, /baselineLanguageRef\.current = value\.language/);
  assert.match(refresh, /deferredExternalConfigRef\.current = false/);
  assert.equal(app.includes('data-testid="language-deferred-notice"'), false,
    "F2-14: the top notice must not duplicate the Settings save-bar notice");
  assert.match(app, /externalLanguagePending=\{pendingExternalLanguage !== null\}/);
  assert.match(app, /onDirtyChange=\{handleSettingsDirtyChange\}/);
  assert.match(app, /onBaselineLanguageChange=\{handleBaselineLanguageChange\}/);
  assert.match(app, /baselineLanguageRef\.current = loaded\.language/);
  assert.match(app, /if \(!dirty && deferredExternalConfigRef\.current\)/);
  assert.match(app, /void refreshSharedConfig\(\)/);

  const settings = await readFile(new URL("./components/SettingsPanel.tsx", import.meta.url), "utf8");
  assert.match(settings, /data-testid="settings-language-pending"/);
  assert.match(settings, /settings\.externalLanguagePending/);
  assert.match(settings, /shouldAdoptExternalSettings\(loaded, draft, busy\)/);
  assert.match(settings, /\[externalRefreshToken\]/);
  assert.match(settings, /onDirtyChange\?\.\(draftDirty \|\| busy \|\| languageSaving\)/);
  assert.match(settings, /externalSettings\?: Settings \| null/);
  assert.match(settings, /onDirtyChange\?: \(dirty: boolean\) => void/);
  assert.match(settings, /onBaselineLanguageChange\?: \(language: Language\) => void/);
  assert.match(settings, /const loadedLanguage = loaded\?\.language \?\? null;/);
  assert.match(settings, /onBaselineLanguageChange\?\.\(loadedLanguage\)/);
  const adoptStart = settings.indexOf("External config changes");
  assert.ok(adoptStart >= 0);
  const adoptEnd = settings.indexOf("const edit =", adoptStart);
  const adopt = settings.slice(adoptStart, adoptEnd);
  assert.ok(
    adopt.indexOf("shouldAdoptExternalSettings") < adopt.indexOf("setDraft({ ...next })"),
    "external settings must be rejected before replacing the draft",
  );
});

test("external settings adoption is clean-only and never clobbers a dirty or busy editor", () => {
  const loaded = normalizeSettings({
    config_directory: "/tmp",
    default_shell: "bash",
    backup_keep: 3,
    log_keep: 4,
    language: "en",
  });
  assert.equal(shouldAdoptExternalSettings(loaded, { ...loaded }, false), true);
  assert.equal(shouldAdoptExternalSettings(loaded, { ...loaded, language: "zh" }, false), false);
  assert.equal(shouldAdoptExternalSettings(loaded, { ...loaded, backup_keep: 9 }, false), false);
  assert.equal(shouldAdoptExternalSettings(loaded, { ...loaded }, true), false);
  assert.equal(shouldAdoptExternalSettings(null, null, false), true);
  assert.equal(shouldAdoptExternalSettings(null, null, true), false);
});

test("dirty Settings compares external language against the persisted baseline, not the live draft", () => {
  // Repro A: baseline/loaded en, UI draft zh, external snapshot still en.
  // Comparing against the live UI would show a false "external change" notice;
  // comparing against the persisted baseline ignores it.
  assert.equal(decideExternalLanguage(true, "en", "en"), "ignore");
  // Repro B: baseline/loaded en, UI draft zh, another frontend saves zh.
  // Comparing against the live UI would skip deferral; baseline comparison
  // records the deferred snapshot so the clean transition re-reads config.
  assert.equal(decideExternalLanguage(true, "zh", "en"), "defer");
  // Clean editors apply the snapshot directly, and dirty editors with an
  // external change to the other language defer it.
  assert.equal(decideExternalLanguage(false, "zh", "en"), "apply");
  assert.equal(decideExternalLanguage(false, "en", "en"), "apply");
  assert.equal(decideExternalLanguage(true, "en", "zh"), "defer");
});

test("the deferred external-language notice is localized in both languages", () => {
  const en = t("en", "settings.externalLanguagePending");
  const zh = t("zh", "settings.externalLanguagePending");
  assert.ok(en.trim().length > 0 && zh.trim().length > 0);
  assert.notEqual(en, zh);
  assert.match(zh, /[一-鿿]/);
});

test("tier A polish copy is present and translated in both languages", () => {
  const keys = [
    "sync.title",
    "table.deleteArming",
    "table.deleteArmingStatus",
    "wizard.previewReady",
    "wizard.removeRestrictionPathAria",
    "wizard.removeFixedArgumentAria",
    "wizard.removeEnvAria",
    "settings.discardConfirm",
    "settings.discardConfirmAction",
  ] as const;
  for (const key of keys) {
    const enValue = t("en", key);
    const zhValue = t("zh", key);
    assert.ok(enValue.trim().length > 0, `en:${key} is empty`);
    assert.ok(zhValue.trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(enValue, zhValue, `${key} is not translated`);
  }
  assert.equal(t("en", "sync.title"), "Sync");
  assert.equal(t("zh", "sync.title"), "同步");
  assert.equal(t("en", "wizard.previewReady", { results: resultCountLabel(2, "en") }), "Preview ready: 2 results.");
  assert.equal(t("en", "wizard.previewReady", { results: resultCountLabel(1, "en") }), "Preview ready: 1 result.");
  assert.equal(t("zh", "table.deleteArming"), "准备中…");
  assert.equal(t("en", "table.confirmDelete"), "Confirm delete");
  assert.equal(t("zh", "table.confirmDelete"), "确认删除");
});

test("tier B busy and search copy exists in both languages", () => {
  for (const key of [
    "aliases.searching",
    "aliases.refreshing",
    "generated.copyFailed",
    "table.updating",
    "table.deleting",
    "shellSetup.reenabling",
    "shellSetup.disabling",
    "shellSetup.enablingDetected",
    "shellSetup.ignoringDetected",
  ] as const) {
    assert.ok(t("en", key).trim().length > 0, `en:${key} is empty`);
    assert.ok(t("zh", key).trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(t("en", key), t("zh", key), `${key} must be translated`);
  }
});

test("tier A accessibility copy exists in both languages", () => {
  for (const key of [
    "settings.retry",
    "generated.previewReady",
    "generated.reloadReady",
    "shellSetup.shellPreviewReady",
    "shellSetup.shellResultReady",
    "shellSetup.wizardPreviewReady",
    "shellSetup.wizardResultReady",
    "doctor.rescanComplete",
  ] as const) {
    const enValue = t("en", key);
    const zhValue = t("zh", key);
    assert.ok(enValue.trim().length > 0, `en:${key} is empty`);
    assert.ok(zhValue.trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(enValue, zhValue, `${key} must be translated`);
  }
  assert.equal(t("en", "settings.retry"), "Retry");
  assert.equal(t("zh", "settings.retry"), "重试");
  assert.equal(t("en", "doctor.rescanComplete", { count: findingCountLabel(3, "en") }), "Rescan complete: 3 findings.");
  assert.equal(t("en", "doctor.rescanComplete", { count: findingCountLabel(1, "en") }), "Rescan complete: 1 finding.");
  assert.equal(t("zh", "doctor.rescanComplete", { count: findingCountLabel(3, "zh") }), "重新扫描完成：3 个问题。");
  assert.equal(t("en", "shellSetup.wizardPreviewReady", { shells: shellCountLabel(2, "en") }), "Preview ready for 2 shells.");
  assert.equal(t("en", "shellSetup.wizardPreviewReady", { shells: shellCountLabel(1, "en") }), "Preview ready for 1 shell.");
  assert.equal(t("zh", "shellSetup.wizardPreviewReady", { shells: shellCountLabel(2, "zh") }), "已为 2 个 Shell 生成预览。");
  assert.equal(t("zh", "shellSetup.shellResultReady", { shell: "Bash" }), "Bash 的设置结果已就绪。");
});

test("tier C copy is translated, action-oriented, and free of icon glyphs", () => {
  for (const key of [
    "aliases.add",
    "status.collapse",
    "status.expand",
    "wizard.preview",
    "wizard.renderPreview",
    "import.chooseFile",
    "import.noFile",
    "settings.navAria",
    "settings.navGeneral",
    "settings.navShell",
    "settings.navUninstall",
    "settings.discardConfirmKeep",
  ] as const) {
    const enValue = t("en", key);
    const zhValue = t("zh", key);
    assert.ok(enValue.trim().length > 0, `en:${key} is empty`);
    assert.ok(zhValue.trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(enValue, zhValue, `${key} is not translated`);
  }
  assert.equal(t("en", "wizard.renderPreview"), "Render preview");
  assert.equal(t("zh", "wizard.renderPreview"), "渲染预览");
  assert.equal(t("en", "aliases.add").includes("+"), false, "the add action draws its own icon");
  for (const language of ["en", "zh"] as const) {
    for (const key of translationKeys()) {
      assert.equal(/[☰▲▼×]/.test(t(language, key)), false, `${language}:${key} still embeds an icon glyph`);
    }
  }
});

test("tier B context labels keep the visible label prefix and differ per target", () => {
  const params = { shell: "Bash", shells: "Bash", index: 1, title: "Out of date", summary: "old (Bash)" };
  const cases = [
    ["shellSetup.enableAria", "shellSetup.enable"],
    ["shellSetup.disableAria", "shellSetup.disable"],
    ["shellSetup.updateAria", "shellSetup.update"],
    ["shellSetup.installLoaderAria", "shellSetup.installLoader"],
    ["shellSetup.repairLoaderAria", "shellSetup.repairLoader"],
    ["shellSetup.removeLoaderAria", "shellSetup.removeLoader"],
    ["shellSetup.reenableAria", "shellSetup.reenable"],
    ["shellSetup.ignoreAria", "shellSetup.ignore"],
    ["shellSetup.disableShellAria", "shellSetup.disableShell"],
    ["shellSetup.enableDetectedAria", "shellSetup.enableDetected"],
    ["shellSetup.ignoreDetectedAria", "shellSetup.ignoreDetected"],
    ["shellSetup.closeResultAria", "common.close"],
    ["shellSetup.cancelEditorAria", "common.cancel"],
    ["shellSetup.previewEditorAria", "shellSetup.preview"],
    ["shellSetup.applyEditorAria", "shellSetup.apply"],
    ["shellSetup.clearExecutableAria", "shellSetup.clearExecutable"],
    ["shellSetup.clearProfileAria", "shellSetup.clearProfile"],
    ["shellSetup.rescanShellAria", "shellSetup.rescan"],
    ["shellSetup.rescanWizardAria", "shellSetup.rescan"],
    ["generated.copyPreviewAria", "common.copy"],
    ["generated.copyReloadAria", "common.copy"],
    ["generated.copySyncResultAria", "common.copy"],
    ["doctor.copySuggestionAria", "doctor.copySuggestion"],
    ["doctor.copyMetadataAria", "doctor.copyMetadata"],
    ["settings.cancelAria", "common.cancel"],
    ["uninstall.cancelReviewAria", "common.cancel"],
  ] as const;
  for (const [aria, visible] of cases) {
    for (const language of ["en", "zh"] as const) {
      const label = t(language, aria, params);
      assert.ok(label.trim().length > 0, `${language}:${aria} is empty`);
      assert.ok(label.startsWith(t(language, visible)),
        `${language}:${aria} (${label}) must start with visible label ${t(language, visible)}`);
    }
    assert.notEqual(t("en", aria, params), t("zh", aria, params), `${aria} must be translated`);
  }
  for (const language of ["en", "zh"] as const) {
    const action = t(language, "doctor.actionSync");
    assert.ok(t(language, "doctor.actionAria", { action, context: "Bash — Out of date" }).startsWith(action),
      `${language}: doctor.actionAria must keep the visible action first`);
  }
  assert.equal(t("en", "shellSetup.enableAria", { shell: "Bash" }), "Enable Bash");
  assert.equal(t("zh", "shellSetup.enableAria", { shell: "Bash" }), "启用 Bash");
  assert.equal(t("en", "shellSetup.disableShellAria", { shell: "Bash" }), "Disable Bash (startup notice, persistent)");
  assert.equal(t("en", "doctor.copySuggestionAria", { index: 1, title: "Stale" }), "Copy suggestion: 1 — Stale");
  assert.equal(t("zh", "doctor.copyMetadataAria", { summary: "old (Bash)" }), "复制元数据：old (Bash)");
  // WCAG 2.5.3 Label in Name: the banner Copy button's accessible name must
  // start with and contain its visible label ("Copy reload command").
  for (const language of ["en", "zh"] as const) {
    const visible = t(language, "shellSetup.copyReload");
    for (const shell of ["Bash", "Zsh", "PowerShell 7"]) {
      const name = t(language, "generated.copyReloadAria", { shell });
      assert.ok(name.startsWith(visible), `${language}: ${name} must start with ${visible}`);
      assert.ok(name.includes(visible), `${language}: ${name} must contain ${visible}`);
    }
  }
  assert.equal(t("en", "generated.copyReloadAria", { shell: "Bash" }), "Copy reload command (Bash)");
  assert.equal(t("zh", "generated.copyReloadAria", { shell: "Bash" }), "复制重新加载命令（Bash）");
});

test("tier B accessible names stay distinct across shells, findings and overrides", () => {
  const shells = ["Bash", "Zsh", "PowerShell 5.1", "PowerShell 7"];
  const shellKeys = [
    "shellSetup.enableAria",
    "shellSetup.disableAria",
    "shellSetup.updateAria",
    "shellSetup.installLoaderAria",
    "shellSetup.repairLoaderAria",
    "shellSetup.removeLoaderAria",
    "shellSetup.reenableAria",
    "shellSetup.ignoreAria",
    "shellSetup.disableShellAria",
    "shellSetup.enableDetectedAria",
    "shellSetup.ignoreDetectedAria",
    "shellSetup.closeResultAria",
    "shellSetup.cancelEditorAria",
    "shellSetup.previewEditorAria",
    "shellSetup.applyEditorAria",
    "shellSetup.clearExecutableAria",
    "shellSetup.clearProfileAria",
    "generated.copyReloadAria",
    "generated.copySyncResultAria",
  ] as const;
  for (const key of shellKeys) {
    for (const language of ["en", "zh"] as const) {
      const names = shells.map((shell) => t(language, key, { shell, shells: shell }));
      assert.equal(new Set(names).size, shells.length, `${language}:${key} must be unique per shell`);
    }
  }
  for (const language of ["en", "zh"] as const) {
    const suggestions = [0, 1, 2].map((index) => t(language, "doctor.copySuggestionAria", {
      index: index + 1,
      title: "Out of date",
    }));
    assert.equal(new Set(suggestions).size, 3, `${language}: suggestion copy names must differ per finding`);
    const metadata = shells.map((shell) => t(language, "doctor.copyMetadataAria", { summary: `old (${shell})` }));
    assert.equal(new Set(metadata).size, shells.length, `${language}: override copy names must differ per target`);
    const actions = shells.map((shell) => t(language, "doctor.actionAria", {
      action: t(language, "doctor.actionSync"),
      context: `${shell} — Out of date`,
    }));
    assert.equal(new Set(actions).size, shells.length, `${language}: finding action names must differ per target`);
  }
});

test("tier B busy accessible names keep the visible busy label prefix", () => {
  const cases = [
    ["shellSetup.reenableBusyAria", "shellSetup.reenabling", "shell"],
    ["shellSetup.disableShellBusyAria", "shellSetup.disabling", "shell"],
    ["shellSetup.enableDetectedBusyAria", "shellSetup.enablingDetected", "shells"],
    ["shellSetup.ignoreDetectedBusyAria", "shellSetup.ignoringDetected", "shells"],
    ["shellSetup.previewEditorBusyAria", "shellSetup.previewing", "shell"],
    ["shellSetup.applyEditorBusyAria", "shellSetup.applying", "shell"],
  ] as const;
  for (const [aria, visible, param] of cases) {
    for (const language of ["en", "zh"] as const) {
      const params = { shell: "Bash", shells: "Bash, Zsh" };
      const label = t(language, aria, params);
      assert.ok(label.trim().length > 0, `${language}:${aria} is empty`);
      assert.ok(label.startsWith(t(language, visible)),
        `${language}:${aria} (${label}) must start with visible busy label ${t(language, visible)}`);
      const names = ["Bash", "Zsh", "PowerShell 5.1"].map((shell) => t(language, aria, { [param]: shell }));
      assert.equal(new Set(names).size, names.length, `${language}:${aria} must stay unique per shell`);
    }
    assert.notEqual(
      t("en", aria, { shell: "Bash", shells: "Bash" }),
      t("zh", aria, { shell: "Bash", shells: "Bash" }),
      `${aria} must be translated`,
    );
  }
  assert.equal(t("en", "shellSetup.reenableBusyAria", { shell: "Bash" }), "Re-enabling…: Bash");
  assert.equal(t("zh", "shellSetup.previewEditorBusyAria", { shell: "Bash" }), "预览中…：Bash");
});

test("tier C: landmark and skip-link copy exists in both languages", () => {
  for (const key of [
    "shellSetup.bannerRegion",
    "nav.skipToMain",
  ] as const) {
    const enValue = t("en", key);
    const zhValue = t("zh", key);
    assert.ok(enValue.trim().length > 0, `en:${key} is empty`);
    assert.ok(zhValue.trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(enValue, zhValue, `${key} must be translated`);
  }
  assert.equal(t("en", "nav.skipToMain"), "Skip to main content");
  assert.equal(t("zh", "nav.skipToMain"), "跳到主内容");
});

test("review final: retry and alias load copy exists in both languages", () => {
  for (const key of [
    "aliases.loadError",
    "settings.retryAria",
    "shellSetup.retryAria",
  ] as const) {
    const enValue = t("en", key);
    const zhValue = t("zh", key);
    assert.ok(enValue.trim().length > 0, `en:${key} is empty`);
    assert.ok(zhValue.trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(enValue, zhValue, `${key} must be translated`);
  }
  assert.equal(t("en", "settings.retryAria"), "Retry loading settings");
  assert.equal(t("zh", "settings.retryAria"), "重试加载设置");
  assert.equal(t("en", "shellSetup.retryAria"), "Retry shell status");
  assert.equal(t("zh", "shellSetup.retryAria"), "重试检测 Shell 状态");
  assert.equal(t("en", "aliases.loadError", { error: "boom" }), "Unable to load aliases: boom");
  assert.equal(t("zh", "aliases.loadError", { error: "boom" }), "无法加载别名：boom");
});



test("C-04: English copy never uses mechanical shell(s)/finding(s)/result(s) plurals", () => {
  for (const key of translationKeys()) {
    assert.doesNotMatch(t("en", key), /\(s\)/, `en:${key} still uses a mechanical plural`);
  }
  assert.equal(shellCountLabel(0, "en"), "0 shells");
  assert.equal(shellCountLabel(1, "en"), "1 shell");
  assert.equal(shellCountLabel(2, "en"), "2 shells");
  assert.equal(shellCountLabel(0, "zh"), "0 个 Shell");
  assert.equal(findingCountLabel(1, "en"), "1 finding");
  assert.equal(findingCountLabel(4, "en"), "4 findings");
  assert.equal(resultCountLabel(1, "en"), "1 result");
  assert.equal(resultCountLabel(2, "en"), "2 results");
  assert.equal(t("en", "autoSync.success", { shells: shellCountLabel(1, "en"), revision: 3 }), "Saved and synced 1 shell at revision 3.");
  assert.equal(t("en", "autoSync.success", { shells: shellCountLabel(2, "en"), revision: 5 }), "Saved and synced 2 shells at revision 5.");
});

test("C-11: Chinese reload terminology is unified on 重新加载", () => {
  for (const key of translationKeys()) {
    assert.equal(t("zh", key).includes("重载"), false, `zh:${key} still uses 重载`);
  }
  for (const key of [
    "generated.reloadTitle",
    "generated.reloadTitlePosix",
    "generated.reloadTitlePowerShell",
    "generated.reloadExplanation",
    "generated.reloadHover",
    "autoSync.reloadTitle",
    "doctor.reloadAfterSync",
    "doctor.reloadAfterInstall",
    "shellSetup.resultReload",
  ] as const) {
    assert.match(t("zh", key), /重新加载/, key);
  }
  // R-3/D-31: the Settings bar action discards the draft (and reloads the
  // persisted values) under the same label as the alias dialog; the Sync
  // card button names the command action instead of repeating the card title.
  assert.equal(t("en", "settings.reload"), "Discard changes");
  assert.equal(t("zh", "settings.reload"), "放弃更改");
  assert.equal(t("en", "generated.showReload"), "Show command");
  assert.equal(t("zh", "generated.showReload"), "显示命令");
  assert.equal(t("en", "generated.showFile"), "Preview");
  assert.equal(t("zh", "generated.showFile"), "预览");
});

test("C-10: the search placeholder names the searchable fields instead of repeating the label", () => {
  assert.equal(t("en", "aliases.search"), "Search aliases");
  assert.equal(t("en", "aliases.searchPlaceholder"), "Name, target, description, or tag");
  assert.equal(t("zh", "aliases.search"), "搜索别名");
  assert.equal(t("zh", "aliases.searchPlaceholder"), "名称、目标、描述或标签");
});

test("m-06: settings copy states that language applies immediately", () => {
  assert.match(t("en", "settings.hint"), /Language applies immediately/);
  assert.match(t("en", "settings.hint"), /Other changes are applied only when you save/);
  assert.match(t("zh", "settings.hint"), /语言会立即生效/);
  assert.equal(t("en", "settings.languageHint"), "Applies immediately.");
  assert.equal(t("zh", "settings.languageHint"), "立即生效。");
});


test("C-06: the fixed-arguments placeholder hint includes a concrete example", () => {
  for (const language of ["en", "zh"] as const) {
    const hint = t(language, "wizard.fixedArgsHint");
    assert.match(hint, /\{\{args\}\}/);
    assert.match(hint, /\{\{\{\{args\}\}\}\}/);
    assert.match(hint, /echo/, `${language} hint should show a concrete example`);
  }
  assert.match(t("en", "wizard.fixedArgsHint"), /two fixed arguments/);
  assert.match(t("zh", "wizard.fixedArgsHint"), /两个固定参数/);
  assert.equal(t("en", "wizard.fixedArgsHint").includes("`echo {{{{args}}}}`"), false,
    "echo and the literal placeholder must be two separate fixed arguments");
});
