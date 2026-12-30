import { useEffect, useRef, useState } from "react";
import type { LocalizedMessage, Settings, ShellStatus } from "../lib";
import {
  SHELLS,
  configDirExampleCommand,
  configDirExplanation,
  configDirPlatformLabel,
  copyToClipboard,
  detectPathPlatform,
  focusIsLost,
  isImeComposing,
  localized,
  normalizeSettings,
  parseKeepCountInput,
  resolveBusyTrigger,
  rebaseDraftAfterLanguageSave,
  settingsDirty,
  settingsPatch,
  settingsValidation,
  shouldAdoptExternalSettings,
  shellLabel,
  storageErrorMessage,
  tauriInvoke,
} from "../lib";
import type { Language } from "../i18n";
import { LANGUAGES, isLanguage, t as translate } from "../i18n";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Badge } from "./Badge";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { InfoTip } from "./InfoTip";
import { ShellSettingsPanel } from "./ShellSettingsPanel";
import { Switch } from "./Switch";
import { useToast } from "./Toast";
import { UninstallPanel } from "./UninstallPanel";

type SettingsSection = "general" | "shell" | "data" | "advanced" | "danger";

const SETTINGS_NAV: ReadonlyArray<{ id: SettingsSection; labelKey: "settings.navGeneral" | "settings.navShell" | "settings.navData" | "settings.navAdvanced" | "settings.navDanger"; icon: IconName }> = [
  { id: "general", labelKey: "settings.navGeneral", icon: "dashboard" },
  { id: "shell", labelKey: "settings.navShell", icon: "terminal" },
  { id: "data", labelKey: "settings.navData", icon: "database" },
  { id: "advanced", labelKey: "settings.navAdvanced", icon: "sliders" },
  { id: "danger", labelKey: "settings.navDanger", icon: "alert-triangle" },
];

export function SettingsPanel({
  focusShellsToken = 0,
  onShellsChanged,
  shellStatuses = [],
  active = true,
  externalRefreshToken = 0,
  externalSettings = null,
  externalLanguagePending = false,
  onDirtyChange,
  onBaselineLanguageChange,
  onSettingsSaved,
  onOpenImport,
  onOpenExport,
  onUninstalled,
}: {
  focusShellsToken?: number;
  onShellsChanged?: () => void;
  shellStatuses?: ShellStatus[];
  active?: boolean;
  /** Bumped by App after a focus/visibility re-read of `config_get`. */
  externalRefreshToken?: number;
  /** Fresh shared settings snapshot; only adopted while the editor is clean. */
  externalSettings?: Settings | null;
  /** An external language change is deferred until this draft is saved/discarded. */
  externalLanguagePending?: boolean;
  /** Reports whether the Settings editor is dirty or busy (App defers updates). */
  onDirtyChange?: (dirty: boolean) => void;
  /** Reports the persisted `loaded.language` baseline for dirty comparisons. */
  onBaselineLanguageChange?: (language: Language) => void;
  /** Shares the persisted settings snapshot so other pages (for example the
   * alias wizard's working-directory policy) see saved changes immediately. */
  onSettingsSaved?: (settings: Settings) => void;
  /** Opens the shared Import dialog (Data & backup). */
  onOpenImport?: () => void;
  /** Opens the shared Export dialog (Data & backup). */
  onOpenExport?: () => void;
  /** Called after the Danger zone uninstall completes. */
  onUninstalled?: () => void;
}) {
  const { language, setLanguage, t } = useI18n();
  const latest = useLatestI18n();
  const toast = useToast();
  const [section, setSection] = useState<SettingsSection>("general");
  const [loaded, setLoaded] = useState<Settings | null>(null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [retryingLoad, setRetryingLoad] = useState(false);
  const retryingLoadRef = useRef(false);
  const retryButtonRef = useRef<HTMLButtonElement | null>(null);
  const loadErrorRef = useRef<HTMLParagraphElement | null>(null);
  const retryFocusTargetRef = useRef<"title" | "retry" | null>(null);
  const [retryFocusToken, setRetryFocusToken] = useState(0);
  const [platform] = useState(() => detectPathPlatform());
  const [languageSaving, setLanguageSaving] = useState(false);
  const [pendingDiscard, setPendingDiscard] = useState<"cancel" | "reload" | null>(null);
  const discardConfirmRef = useRef<HTMLButtonElement | null>(null);
  const keepEditingRef = useRef<HTMLButtonElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);
  const reloadButtonRef = useRef<HTMLButtonElement | null>(null);
  const returnFocusRef = useRef<"cancel" | "reload" | null>(null);
  /** Which bar action just cleaned the draft; drives focus after the bar unmounts. */
  const barFocusIntentRef = useRef<"save" | "cancel" | "reload" | null>(null);
  const saveFocusRef = useRef<BusyFocusRequest | null>(null);
  const saveButtonRef = useRef<HTMLButtonElement | null>(null);
  const exampleCommand = configDirExampleCommand(platform);

  // Disabling Save while it runs drops keyboard focus to <body>; return it
  // once the save settles unless the user moved focus elsewhere.
  useBusyFocus(busy, saveFocusRef);

  // Opening the discard confirmation focuses the safe "Keep editing" action;
  // closing returns focus to the trigger that opened it (or the main Cancel
  // after discarding).
  useEffect(() => {
    if (pendingDiscard) {
      keepEditingRef.current?.focus();
      return;
    }
    const target = returnFocusRef.current;
    returnFocusRef.current = null;
    if (target === "cancel") cancelButtonRef.current?.focus();
    else if (target === "reload") reloadButtonRef.current?.focus();
  }, [pendingDiscard]);

  // "Open shell setup" from a preflight/banner lands on Shell integration.
  useEffect(() => {
    if (focusShellsToken > 0) setSection("shell");
  }, [focusShellsToken]);

  const load = async () => {
    setError(null);
    setPendingDiscard(null);
    try {
      const value = normalizeSettings(await tauriInvoke("config_get"));
      setLoaded(value);
      setDraft({ ...value });
      setLanguage(value.language);
    } catch (reason) {
      setError(String(reason));
    }
  };

  useEffect(() => { void load(); }, []);

  // Retry keeps the error + button mounted (focus stays on the button, never
  // <body>); success lands on the Settings title, failure returns to Retry.
  const retryLoad = async () => {
    if (retryingLoadRef.current) return;
    retryingLoadRef.current = true;
    setRetryingLoad(true);
    let ok = false;
    setPendingDiscard(null);
    try {
      const value = normalizeSettings(await tauriInvoke("config_get"));
      setLoaded(value);
      setDraft({ ...value });
      setLanguage(value.language);
      setError(null);
      ok = true;
    } catch (reason) {
      setError(String(reason));
    } finally {
      retryingLoadRef.current = false;
      setRetryingLoad(false);
    }
    retryFocusTargetRef.current = ok ? "title" : "retry";
    setRetryFocusToken((value) => value + 1);
  };

  useEffect(() => {
    if (retryFocusToken === 0) return;
    const target = retryFocusTargetRef.current;
    retryFocusTargetRef.current = null;
    const activeElement = document.activeElement;
    if (target === "title") {
      // The Retry button unmounted; only take focus when it was actually lost,
      // never stealing it from a control the user moved to during the retry.
      if (focusIsLost(activeElement, document.body)) document.getElementById("settings-title")?.focus();
    } else if (target === "retry") {
      // On failure the button stays mounted; restore only when focus was lost
      // or remains on that Retry button, never from another focused control.
      if (focusIsLost(activeElement, document.body) || activeElement === retryButtonRef.current) {
        (retryButtonRef.current ?? loadErrorRef.current)?.focus();
      }
    }
  }, [retryFocusToken]);

  const draftDirty = Boolean(loaded && draft && settingsDirty(loaded, draft));
  useEffect(() => {
    onDirtyChange?.(draftDirty || busy || languageSaving);
  }, [draftDirty, busy, languageSaving]);

  const focusAfterBarUnmount = (intent: "save" | "cancel" | "reload") => {
    const activeElement = document.activeElement;
    if (!focusIsLost(activeElement, document.body)) return;
    if (intent === "reload" && reloadButtonRef.current?.isConnected) {
      reloadButtonRef.current.focus();
      return;
    }
    if (intent === "cancel" && cancelButtonRef.current?.isConnected) {
      cancelButtonRef.current.focus();
      return;
    }
    // The sticky save bar and its buttons unmounted with the clean transition:
    // land on the page title so the next Tab continues from Settings instead
    // of restarting at the skip link from <body>.
    document.getElementById("settings-title")?.focus();
  };

  // When Save / Discard / Reload clean the draft the sticky bar disappears and
  // takes its focused button with it; move focus to a stable target.
  useEffect(() => {
    if (busy || draftDirty) return;
    const intent = barFocusIntentRef.current;
    if (!intent) return;
    barFocusIntentRef.current = null;
    focusAfterBarUnmount(intent);
  }, [draftDirty, busy]);

  const loadedLanguage = loaded?.language ?? null;
  useEffect(() => {
    if (loadedLanguage) onBaselineLanguageChange?.(loadedLanguage);
  }, [loadedLanguage]);

  // External config changes (CLI/TUI or another window) are adopted only when
  // the editor is clean; a dirty draft is never clobbered and App shows a
  // notice while it defers the language update.
  useEffect(() => {
    // A language save in flight must finish before another snapshot is adopted.
    if (languageSaving || !externalSettings || !shouldAdoptExternalSettings(loaded, draft, busy)) return;
    const next = normalizeSettings(externalSettings);
    setPendingDiscard(null);
    setLoaded({ ...next });
    setDraft({ ...next });
    setLanguage(next.language);
    setError(null);
  }, [externalRefreshToken]);

  const edit = (patch: Partial<Settings>) => {
    setPendingDiscard(null);
    setDraft((value) => (value ? { ...value, ...patch } : value));
    setError(null);
  };

  const changeLanguage = async (value: string) => {
    if (!isLanguage(value) || !loaded || languageSaving || busy) return;
    const next: Language = value;
    const previous = loaded.language;
    if (next === previous) return;
    // Language is marked "Applies immediately": switch the live UI at once and
    // persist only the language against the loaded baseline, so other draft
    // edits stay unsaved and a language-only change never shows the dirty bar.
    // Capture the other dirty fields first: the language save re-reads
    // config.toml, and its response must rebase the draft so external changes
    // to untouched fields are not later re-submitted from stale draft values.
    const dirtyBeforeLanguageSave = draft ? settingsPatch(loaded, draft) : {};
    setPendingDiscard(null);
    // Optimistically move both the baseline and the draft so a language-only
    // change never becomes dirty (no unsaved bar flash) while it persists.
    setLoaded({ ...loaded, language: next });
    setDraft((current) => (current ? { ...current, language: next } : current));
    setLanguage(next);
    setError(null);
    setLanguageSaving(true);
    try {
      // Send only the language field: the backend merges it onto the current
      // config.toml, preserving every other field (including external edits).
      const stored = normalizeSettings(await tauriInvoke("config_save", { settings: { language: next } }));
      setLoaded({ ...stored });
      setDraft(rebaseDraftAfterLanguageSave(stored, dirtyBeforeLanguageSave));
      setLanguage(stored.language);
      onSettingsSaved?.({ ...stored });
      toast.push({ tone: "info", message: localized((_lang, translateFn) => translateFn("settings.languageChanged")) });
    } catch {
      setLoaded((current) => (current ? { ...current, language: previous } : current));
      setDraft((current) => (current ? { ...current, language: previous } : current));
      setLanguage(previous);
      toast.push({ tone: "danger", message: localized((_lang, translateFn) => translateFn("settings.languageChangedFailed")) });
    } finally {
      setLanguageSaving(false);
    }
  };

  const cancel = () => {
    setPendingDiscard(null);
    if (!loaded) return;
    setDraft({ ...loaded });
    setLanguage(loaded.language);
    setError(null);
  };

  // Cancel/Reload never silently throw away an unsaved draft: ask inline first.
  const requestCancel = () => {
    if (draftDirty) {
      setPendingDiscard("cancel");
      return;
    }
    cancel();
  };

  const requestReload = () => {
    if (draftDirty) {
      setPendingDiscard("reload");
      return;
    }
    void load();
  };

  const dismissDiscard = () => {
    if (pendingDiscard) returnFocusRef.current = pendingDiscard;
    setPendingDiscard(null);
  };

  const confirmDiscard = () => {
    const target = pendingDiscard;
    if (target === "reload") {
      // Land on the reload trigger as soon as the confirmation closes so a slow
      // config reload never leaves focus on <body> in between.
      barFocusIntentRef.current = "reload";
      returnFocusRef.current = "reload";
      setPendingDiscard(null);
      void load().then(() => {
        // Slow reloads must not pull focus away if the user moved on.
        const activeElement = document.activeElement;
        const focusWasLost = !activeElement || activeElement === document.body || !activeElement.isConnected;
        if (focusWasLost) reloadButtonRef.current?.focus();
      });
      return;
    }
    if (target === "cancel") {
      barFocusIntentRef.current = "cancel";
      returnFocusRef.current = "cancel";
      cancel();
    }
  };

  const copyExample = async () => {
    try {
      await copyToClipboard(exampleCommand, latest.language());
      toast.push({ tone: "success", message: localized((_lang, translateFn) => translateFn("settings.exampleCopied")) });
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((_lang, translateFn) => translateFn("settings.exampleCopyFailed", { error: String(reason) })) });
    }
  };

  const copyConfigPath = async () => {
    if (!draft) return;
    try {
      await copyToClipboard(draft.config_directory, latest.language());
      toast.push({ tone: "success", message: localized((_lang, translateFn) => translateFn("settings.pathCopied")) });
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((_lang, translateFn) => translateFn("status.copyFailed", { error: String(reason) })) });
    }
  };

  const save = async (trigger?: Element | null) => {
    if (!draft || !loaded || busy || languageSaving) return;
    setPendingDiscard(null);
    const errors = settingsValidation(draft, language);
    if (errors.length > 0) {
      setError(errors.join(" "));
      return;
    }
    // Submit only dirty fields; the backend merges them onto a fresh read of
    // config.toml so external CLI/TUI changes to untouched fields survive.
    const patch = settingsPatch(loaded, draft);
    if (Object.keys(patch).length === 0) {
      setDraft({ ...loaded });
      setError(null);
      return;
    }
    saveFocusRef.current = { target: resolveBusyTrigger(trigger) ?? saveButtonRef.current };
    setBusy(true);
    setError(null);
    try {
      const stored = normalizeSettings(await tauriInvoke("config_save", { settings: patch }));
      barFocusIntentRef.current = "save";
      setLoaded({ ...stored });
      setDraft({ ...stored });
      setLanguage(stored.language);
      onSettingsSaved?.({ ...stored });
      toast.push({
        tone: "success",
        message: localized((lang, translateFn) => translateFn("settings.saved", { directory: stored.config_directory })),
      });
    } catch (reason) {
      // Keep the draft intact so the user can correct the path and retry.
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  const loadFailure = error ? storageErrorMessage(error, language) : null;
  if (!draft) {
    return (
      <section className="panel settings-loading" aria-labelledby="settings-title">
        {error ? (
          <>
            <p ref={loadErrorRef} className="form-error" role="alert">{t("settings.loadError", { error: loadFailure?.message ?? error })}</p>
            {loadFailure?.detail && (
              <details className="error-details">
                <summary>{t("common.technicalDetails")}</summary>
                <pre className="code-block">{loadFailure.detail}</pre>
              </details>
            )}
            <div className="form-actions">
              <button
                type="button"
                ref={retryButtonRef}
                className="btn-secondary"
                aria-label={t("settings.retryAria")}
                aria-busy={retryingLoad || undefined}
                onClick={() => void retryLoad()}
              >
                {t("settings.retry")}
              </button>
            </div>
            {retryingLoad && <p role="status">{t("common.loading")}</p>}
          </>
        ) : (
          <p role="status">{t("common.loading")}</p>
        )}
      </section>
    );
  }

  return (
    <div
      className="settings-layout"
      onKeyDown={(event) => {
        if (!pendingDiscard || busy) return;
        if (event.key !== "Escape" || event.defaultPrevented || isImeComposing(event)) return;
        // A modal dialog owns Escape while it is open; never close the
        // background discard confirmation behind it.
        if (event.target instanceof Element && event.target.closest('[role="dialog"][aria-modal="true"]')) return;
        event.preventDefault();
        // Close the safe confirmation and return focus to its trigger.
        returnFocusRef.current = pendingDiscard;
        setPendingDiscard(null);
      }}
    >
      <nav className="settings-nav" aria-label={t("settings.navAria")}>
        {SETTINGS_NAV.map((item) => (
          <button
            key={item.id}
            type="button"
            className={`settings-nav-item${section === item.id ? " active" : ""}${item.id === "danger" ? " is-danger" : ""}`}
            aria-current={section === item.id ? "page" : undefined}
            onClick={() => setSection(item.id)}
          >
            <Icon name={item.icon} size={16} />
            <span>{t(item.labelKey)}</span>
          </button>
        ))}
      </nav>

      <div className="settings-content">
        <div className="settings-sections">
        <div hidden={section !== "general"} data-settings-section="general">
          <section className="panel settings-section" aria-labelledby="settings-general-title">
            <h2 id="settings-general-title">{t("settings.sectionGeneral")}</h2>
            <div className="settings-group">
              <div className="setting-row">
                <label className="field" htmlFor="settings-language">
                  <span className="field-label">{t("settings.language")}</span>
                  <select
                    id="settings-language"
                    name="language"
                    autoComplete="off"
                    value={draft.language}
                    disabled={busy || languageSaving}
                    aria-busy={busy || languageSaving || undefined}
                    onChange={(event) => void changeLanguage(event.target.value)}
                  >
                    {LANGUAGES.map((option) => <option key={option.value} value={option.value}>{t(option.labelKey)}</option>)}
                  </select>
                </label>
                <Badge tone="info" icon="globe" title={t("settings.languageHint")}>{t("settings.languageImmediate")}</Badge>
              </div>

              <div className="setting-row">
                <label className="field" htmlFor="settings-default-shell">
                  <span className="field-label">{t("settings.defaultShell")}</span>
                  <select id="settings-default-shell" name="default-shell" autoComplete="off" value={draft.default_shell} onChange={(event) => edit({ default_shell: event.target.value })}>
                    {SHELLS.map((shell) => <option key={shell} value={shell}>{shellLabel(shell, language)}</option>)}
                  </select>
                </label>
              </div>

              <div className="setting-row setting-row-switch">
                <div className="switch-copy">
                  <span className="field-label">{t("settings.allowRelativePaths")}</span>
                  <span className="hint">{t("settings.allowRelativePathsHint")}</span>
                </div>
                <Switch
                  name="allow-relative-paths"
                  checked={draft.allow_relative_paths}
                  label={t("settings.allowRelativePaths")}
                  onChange={(checked) => edit({ allow_relative_paths: checked })}
                />
              </div>

              <div className="setting-row setting-row-switch">
                <div className="switch-copy">
                  <span className="field-label">{t("settings.autoSync")}</span>
                  <span className="hint">{t("settings.autoSyncHint")}</span>
                </div>
                <Switch
                  name="auto-sync"
                  checked={draft.auto_sync}
                  label={t("settings.autoSync")}
                  onChange={(checked) => edit({ auto_sync: checked })}
                />
              </div>

            </div>
          </section>
        </div>

        <div hidden={section !== "shell"} data-settings-section="shell">
          <ShellSettingsPanel
            focusToken={focusShellsToken}
            onChanged={onShellsChanged}
            initialStatuses={shellStatuses}
            active={active && section === "shell"}
          />
        </div>

        <div hidden={section !== "data"} data-settings-section="data">
          <section className="panel settings-section" aria-labelledby="settings-data-title">
            <h2 id="settings-data-title">{t("settings.sectionData")}</h2>
            <div className="data-actions">
              {onOpenImport && (
                <div className="data-action-card">
                  <Icon name="upload" size={18} />
                  <div>
                    <h3>{t("settings.dataImportTitle")}</h3>
                    <p className="hint">{t("settings.dataImportHint")}</p>
                  </div>
                  <button type="button" className="btn-secondary" onClick={onOpenImport}>
                    <Icon name="upload" size={14} />
                    <span>{t("settings.dataImportAction")}</span>
                  </button>
                </div>
              )}
              {onOpenExport && (
                <div className="data-action-card">
                  <Icon name="download" size={18} />
                  <div>
                    <h3>{t("settings.dataExportTitle")}</h3>
                    <p className="hint">{t("settings.dataExportHint")}</p>
                  </div>
                  <button type="button" className="btn-secondary" onClick={onOpenExport}>
                    <Icon name="download" size={14} />
                    <span>{t("settings.dataExportAction")}</span>
                  </button>
                </div>
              )}
            </div>

            <div className="settings-group" data-testid="settings-data-retention">
              <h3>{t("settings.dataRetentionTitle")}</h3>
              <div className="setting-row setting-row-inline">
                <label className="field" htmlFor="settings-backup-keep">
                  <span className="field-label">{t("settings.backupKeep")}</span>
                  <input
                    id="settings-backup-keep"
                    type="number"
                    name="backup-keep"
                    autoComplete="off"
                    min={0}
                    step={1}
                    value={draft.backup_keep}
                    onChange={(event) => edit({ backup_keep: parseKeepCountInput(event.target.value, draft.backup_keep) })}
                  />
                </label>
                <label className="field" htmlFor="settings-log-keep">
                  <span className="field-label">{t("settings.logKeep")}</span>
                  <input
                    id="settings-log-keep"
                    type="number"
                    name="log-keep"
                    autoComplete="off"
                    min={0}
                    step={1}
                    value={draft.log_keep}
                    onChange={(event) => edit({ log_keep: parseKeepCountInput(event.target.value, draft.log_keep) })}
                  />
                </label>
              </div>
            </div>

            <div className="settings-group config-folder-card">
              <label className="field field-full" htmlFor="settings-config-directory">
                <span className="field-label">{t("settings.configFolder")}</span>
                <div className="copy-field">
                  <input
                    id="settings-config-directory"
                    name="config-directory"
                    value={draft.config_directory}
                    readOnly
                    aria-readonly="true"
                    aria-label={t("settings.configDirectory")}
                    autoComplete="off"
                    spellCheck={false}
                    aria-describedby="config-directory-hint"
                    title={configDirExplanation(language)}
                  />
                  <button type="button" className="btn-secondary" onClick={() => void copyConfigPath()} disabled={busy}>
                    <Icon name="copy" size={14} />
                    <span>{t("settings.copyPath")}</span>
                  </button>
                </div>
                <span id="config-directory-hint" className="hint" title={configDirExplanation(language)}>
                  {t("settings.configFolderHint")}
                </span>
              </label>
            </div>
          </section>
        </div>

        <div hidden={section !== "advanced"} data-settings-section="advanced">
          <section className="panel settings-section" aria-labelledby="settings-advanced-title">
            <div className="panel-header">
              <h2 id="settings-advanced-title">{t("settings.sectionAdvanced")}</h2>
              <InfoTip label={t("settings.howToChangeConfig")} text={configDirExplanation(language)} />
            </div>
            <div className="settings-group">
              <div className="field field-full">
                <span className="field-label">{t("settings.howToChangeConfig")}</span>
                <span className="hint" title={configDirExplanation(language)}>
                  {t("settings.configDirHintBefore")}
                  {" "}<code>ALIASMGR_CONFIG_DIR=&lt;path&gt;</code> {t("settings.configDirHintAfter")}
                </span>
                <span className="hint" title={configDirExplanation(language)}>
                  {t("settings.configDirExample", {
                    platform: configDirPlatformLabel(platform, language),
                    command: exampleCommand,
                  })}
                </span>
                <span>
                  <button type="button" className="btn-secondary btn-sm" onClick={() => void copyExample()} disabled={busy}>
                    <Icon name="copy" size={14} />
                    <span>{t("settings.copyExample")}</span>
                  </button>
                </span>
              </div>
            </div>
          </section>
        </div>

        <div hidden={section !== "danger"} data-settings-section="danger">
          <UninstallPanel onUninstalled={onUninstalled} />
        </div>

        {error && (
          <p className="form-error" role="alert" data-testid="settings-save-error" data-error-scope="general">
            {section === "general"
              ? storageErrorMessage(error, language).message
              : t("settings.saveErrorScope", { error: storageErrorMessage(error, language).message })}
          </p>
        )}
        {error && storageErrorMessage(error, language).detail && (
          <details className="error-details">
            <summary>{t("common.technicalDetails")}</summary>
            <pre className="code-block">{storageErrorMessage(error, language).detail}</pre>
          </details>
        )}
        </div>

        {externalLanguagePending && draftDirty && (
          <p className="hint settings-language-pending" role="status" data-testid="settings-language-pending">
            {t("settings.externalLanguagePending")}
          </p>
        )}

        {(draftDirty || busy) && (
          <div className="settings-save-bar" role="region" aria-label={t("settings.stickyBarAria")}>
            <p className="settings-unsaved" role="status">
              <span className="status-dot status-dot-warning" aria-hidden="true" />
              <span>{t("settings.unsaved")}</span>
              <span className="hint">{t("settings.otherChangesHint")}</span>
            </p>
            {pendingDiscard && draftDirty ? (
              <div className="discard-confirm" data-testid="settings-discard-confirm">
                <p className="hint warning" role="alert">{t("settings.discardConfirm")}</p>
                <div className="form-actions">
                  <button type="button" ref={keepEditingRef} className="btn-secondary" onClick={dismissDiscard} disabled={busy}>
                    {t("settings.discardConfirmKeep")}
                  </button>
                  <button type="button" ref={discardConfirmRef} className="btn-danger" onClick={confirmDiscard} disabled={busy}>
                    {t("settings.discardConfirmAction")}
                  </button>
                </div>
              </div>
            ) : (
              <div className="settings-save-actions">
                <button type="button" className="btn-secondary" ref={cancelButtonRef} onClick={requestCancel} disabled={busy || languageSaving} aria-label={t("settings.cancelAria")}>{t("common.cancel")}</button>
                <button type="button" className="btn-secondary" ref={reloadButtonRef} onClick={requestReload} disabled={busy || languageSaving}>
                  <Icon name="rotate" size={14} />
                  <span>{t("settings.reload")}</span>
                </button>
                <button type="button" ref={saveButtonRef} className="btn-primary" onClick={(event) => void save(event.currentTarget)} disabled={busy || languageSaving} aria-busy={busy || languageSaving || undefined}>
                  {busy ? t("common.saving") : t("settings.save")}
                </button>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

export default SettingsPanel;
