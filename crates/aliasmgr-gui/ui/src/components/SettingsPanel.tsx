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
  settingsDirty,
  settingsValidation,
  shouldAdoptExternalSettings,
  shellLabel,
  tauriInvoke,
} from "../lib";
import type { Language } from "../i18n";
import { LANGUAGES, isLanguage, t as translate } from "../i18n";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { ShellSettingsPanel } from "./ShellSettingsPanel";

export function SettingsPanel({
  focusShellsToken = 0,
  onShellsChanged,
  shellStatuses = [],
  active = true,
  externalRefreshToken = 0,
  externalSettings = null,
  onDirtyChange,
  onBaselineLanguageChange,
  onSettingsSaved,
}: {
  focusShellsToken?: number;
  onShellsChanged?: () => void;
  shellStatuses?: ShellStatus[];
  active?: boolean;
  /** Bumped by App after a focus/visibility re-read of `config_get`. */
  externalRefreshToken?: number;
  /** Fresh shared settings snapshot; only adopted while the editor is clean. */
  externalSettings?: Settings | null;
  /** Reports whether the Settings editor is dirty or busy (App defers updates). */
  onDirtyChange?: (dirty: boolean) => void;
  /** Reports the persisted `loaded.language` baseline for dirty comparisons. */
  onBaselineLanguageChange?: (language: Language) => void;
  /** Shares the persisted settings snapshot so other pages (for example the
   * alias wizard's working-directory policy) see saved changes immediately. */
  onSettingsSaved?: (settings: Settings) => void;
}) {
  const { language, setLanguage, t } = useI18n();
  const latest = useLatestI18n();
  const [loaded, setLoaded] = useState<Settings | null>(null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [retryingLoad, setRetryingLoad] = useState(false);
  const retryingLoadRef = useRef(false);
  const retryButtonRef = useRef<HTMLButtonElement | null>(null);
  const loadErrorRef = useRef<HTMLParagraphElement | null>(null);
  const retryFocusTargetRef = useRef<"title" | "retry" | null>(null);
  const [retryFocusToken, setRetryFocusToken] = useState(0);
  const [platform] = useState(() => detectPathPlatform());
  const [exampleCopied, setExampleCopied] = useState<LocalizedMessage | null>(null);
  const [exampleError, setExampleError] = useState<LocalizedMessage | null>(null);
  const [pendingDiscard, setPendingDiscard] = useState<"cancel" | "reload" | null>(null);
  const discardConfirmRef = useRef<HTMLButtonElement | null>(null);
  const keepEditingRef = useRef<HTMLButtonElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);
  const reloadButtonRef = useRef<HTMLButtonElement | null>(null);
  const returnFocusRef = useRef<"cancel" | "reload" | null>(null);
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

  const load = async () => {
    setError(null);
    setSaved(null);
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
    setSaved(null);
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
    const active = document.activeElement;
    if (target === "title") {
      // The Retry button unmounted; only take focus when it was actually lost,
      // never stealing it from a control the user moved to during the retry.
      if (focusIsLost(active, document.body)) document.getElementById("settings-title")?.focus();
    } else if (target === "retry") {
      // On failure the button stays mounted; restore only when focus was lost
      // or remains on that Retry button, never from another focused control.
      if (focusIsLost(active, document.body) || active === retryButtonRef.current) {
        (retryButtonRef.current ?? loadErrorRef.current)?.focus();
      }
    }
  }, [retryFocusToken]);

  const draftDirty = Boolean(loaded && draft && settingsDirty(loaded, draft));
  useEffect(() => {
    onDirtyChange?.(draftDirty || busy);
  }, [draftDirty, busy]);

  const loadedLanguage = loaded?.language ?? null;
  useEffect(() => {
    if (loadedLanguage) onBaselineLanguageChange?.(loadedLanguage);
  }, [loadedLanguage]);

  // External config changes (CLI/TUI or another window) are adopted only when
  // the editor is clean; a dirty draft is never clobbered and App shows a
  // notice while it defers the language update.
  useEffect(() => {
    if (!externalSettings || !shouldAdoptExternalSettings(loaded, draft, busy)) return;
    const next = normalizeSettings(externalSettings);
    setPendingDiscard(null);
    setLoaded({ ...next });
    setDraft({ ...next });
    setLanguage(next.language);
    setSaved(null);
    setError(null);
  }, [externalRefreshToken]);

  const edit = (patch: Partial<Settings>) => {
    setPendingDiscard(null);
    setDraft((value) => (value ? { ...value, ...patch } : value));
    setSaved(null);
    setError(null);
  };

  const changeLanguage = (value: string) => {
    if (!isLanguage(value)) return;
    // Apply immediately to the whole UI; Cancel restores the loaded language.
    const next: Language = value;
    edit({ language: next });
    setLanguage(next);
  };

  const cancel = () => {
    setPendingDiscard(null);
    if (!loaded) return;
    setDraft({ ...loaded });
    setLanguage(loaded.language);
    setError(null);
    setSaved(null);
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
      returnFocusRef.current = "reload";
      setPendingDiscard(null);
      void load().then(() => {
        // Slow reloads must not pull focus away if the user moved on.
        const active = document.activeElement;
        const focusWasLost = !active || active === document.body || !active.isConnected;
        if (focusWasLost) reloadButtonRef.current?.focus();
      });
      return;
    }
    if (target === "cancel") {
      returnFocusRef.current = "cancel";
      cancel();
    }
  };

  const copyExample = async () => {
    setExampleError(null);
    setExampleCopied(null);
    try {
      await copyToClipboard(exampleCommand, latest.language());
      setExampleCopied(localized((_lang, translate) => translate("settings.exampleCopied")));
    } catch (reason) {
      setExampleError(localized((_lang, translate) => translate("settings.exampleCopyFailed", { error: String(reason) })));
    }
  };

  const save = async (trigger?: Element | null) => {
    if (!draft || busy) return;
    setPendingDiscard(null);
    const errors = settingsValidation(draft, language);
    if (errors.length > 0) {
      setSaved(null);
      setError(errors.join(" "));
      return;
    }
    saveFocusRef.current = { target: resolveBusyTrigger(trigger) ?? saveButtonRef.current };
    setBusy(true);
    setSaved(null);
    setError(null);
    try {
      const stored = normalizeSettings(await tauriInvoke("config_save", { settings: draft }));
      setLoaded({ ...stored });
      setDraft({ ...stored });
      setLanguage(stored.language);
      onSettingsSaved?.({ ...stored });
      setSaved(translate(stored.language, "settings.saved", { directory: stored.config_directory }));
    } catch (reason) {
      // Keep the draft intact so the user can correct the path and retry.
      setSaved(null);
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  if (!draft) {
    return (
      <section className="panel" aria-labelledby="settings-title">
        {error ? (
          <>
            <p ref={loadErrorRef} className="form-error" role="alert">{t("settings.loadError", { error })}</p>
            <div className="form-actions">
              <button
                type="button"
                ref={retryButtonRef}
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
    <section
      className="panel"
      aria-labelledby="settings-title"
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
      <p className="hint">{t("settings.hint")}</p>

      <div className="settings-grid">
        <div className="field field-full">
          <span title={configDirExplanation(language)}>{t("settings.configDirectory")}</span>
          <input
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
          <span id="config-directory-hint" className="hint" title={configDirExplanation(language)}>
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
            <button type="button" onClick={() => void copyExample()} disabled={busy}>
              {t("settings.copyExample")}
            </button>
          </span>
          {exampleCopied && <span className="hint" role="status">{exampleCopied.render(language, t)}</span>}
          {exampleError && <span className="form-error" role="alert">{exampleError.render(language, t)}</span>}
        </div>

        <label className="field">
          <span>{t("settings.language")}</span>
          <select
            name="language"
            autoComplete="off"
            value={draft.language}
            onChange={(event) => changeLanguage(event.target.value)}
          >
            {LANGUAGES.map((option) => <option key={option.value} value={option.value}>{t(option.labelKey)}</option>)}
          </select>
          <span className="hint">{t("settings.languageHint")}</span>
        </label>

        <label className="field">
          <span>{t("settings.defaultShell")}</span>
          <select name="default-shell" autoComplete="off" value={draft.default_shell} onChange={(event) => edit({ default_shell: event.target.value })}>
            {SHELLS.map((shell) => <option key={shell} value={shell}>{shellLabel(shell, language)}</option>)}
          </select>
        </label>

        <label className="field">
          <span>{t("settings.backupKeep")}</span>
          <input
            type="number"
            name="backup-keep"
            autoComplete="off"
            min={0}
            step={1}
            value={draft.backup_keep}
            onChange={(event) => edit({ backup_keep: parseKeepCountInput(event.target.value, draft.backup_keep) })}
          />
        </label>

        <label className="field">
          <span>{t("settings.logKeep")}</span>
          <input
            type="number"
            name="log-keep"
            autoComplete="off"
            min={0}
            step={1}
            value={draft.log_keep}
            onChange={(event) => edit({ log_keep: parseKeepCountInput(event.target.value, draft.log_keep) })}
          />
        </label>

        <label className="check-row field-full">
          <input
            type="checkbox"
            name="allow-relative-paths"
            checked={draft.allow_relative_paths}
            onChange={(event) => edit({ allow_relative_paths: event.target.checked })}
          />
          <span>{t("settings.allowRelativePaths")}</span>
        </label>

        <label className="check-row field-full">
          <input
            type="checkbox"
            name="auto-sync"
            checked={draft.auto_sync}
            onChange={(event) => edit({ auto_sync: event.target.checked })}
          />
          <span>{t("settings.autoSync")}</span>
        </label>
      </div>

      {loaded && settingsDirty(loaded, draft) && <p className="hint" role="status">{t("settings.unsaved")}</p>}
      {pendingDiscard && draftDirty && (
        <div className="discard-confirm" data-testid="settings-discard-confirm">
          <p className="hint warning" role="alert">{t("settings.discardConfirm")}</p>
          <div className="form-actions">
            <button type="button" ref={keepEditingRef} onClick={dismissDiscard} disabled={busy}>
              {t("settings.discardConfirmKeep")}
            </button>
            <button type="button" ref={discardConfirmRef} className="btn-danger" onClick={confirmDiscard} disabled={busy}>
              {t("settings.discardConfirmAction")}
            </button>
          </div>
        </div>
      )}
      {saved && <p role="status">{saved}</p>}
      {error && <p className="form-error" role="alert">{error}</p>}

      <div className="form-actions">
        <button type="button" ref={cancelButtonRef} onClick={requestCancel} disabled={busy} aria-label={t("settings.cancelAria")}>{t("common.cancel")}</button>
        <button type="button" ref={reloadButtonRef} onClick={requestReload} disabled={busy}>{t("settings.reload")}</button>
        <button type="button" ref={saveButtonRef} className="btn-primary" onClick={(event) => void save(event.currentTarget)} disabled={busy}>
          {busy ? t("common.saving") : t("settings.save")}
        </button>
      </div>

      <ShellSettingsPanel
        focusToken={focusShellsToken}
        onChanged={onShellsChanged}
        initialStatuses={shellStatuses}
        active={active}
      />
    </section>
  );
}

export default SettingsPanel;
