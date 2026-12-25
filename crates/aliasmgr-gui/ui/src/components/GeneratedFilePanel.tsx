import { useEffect, useRef, useState } from "react";
import type { LocalizedMessage, StatusAnnouncement, SyncRun } from "../lib";
import {
  SHELLS,
  copyToClipboard,
  generatedPreviewErrorMessage,
  loaderErrorMessage,
  localized,
  nextStatusAnnouncement,
  normalizeSyncRun,
  reloadCommandExplanation,
  reloadCommandLabel,
  reloadHover,
  resolveBusyTrigger,
  shellLabel,
  showsSyncReloadCommand,
  syncAliasesArgs,
  syncErrorMessage,
  syncFailureMessage,
  tauriInvoke,
} from "../lib";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";

type RunKind = "generated_preview" | "reload_command" | "sync_aliases";

export function GeneratedFilePanel() {
  const { language, t } = useI18n();
  const latest = useLatestI18n();
  const [shell, setShell] = useState<string>("bash");
  const [preview, setPreview] = useState("");
  const [reload, setReload] = useState("");
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [copied, setCopied] = useState<LocalizedMessage | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [copyError, setCopyError] = useState<LocalizedMessage | null>(null);
  const [busy, setBusy] = useState<RunKind | null>(null);
  const [exporting, setExporting] = useState(false);
  const [exportNotice, setExportNotice] = useState<LocalizedMessage | null>(null);
  const [exportError, setExportError] = useState<LocalizedMessage | null>(null);
  const [syncRun, setSyncRun] = useState<SyncRun | null>(null);
  const [syncMessage, setSyncMessage] = useState<LocalizedMessage | null>(null);
  const [syncError, setSyncError] = useState<LocalizedMessage | null>(null);
  const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [reloadAnnouncement, setReloadAnnouncement] = useState<StatusAnnouncement | null>(null);
  const requestToken = useRef(0);
  const previewSlot = useRef<0 | 1>(0);
  const reloadSlot = useRef<0 | 1>(0);
  const focusRef = useRef<BusyFocusRequest | null>(null);
  const exportFocusRef = useRef<BusyFocusRequest | null>(null);

  // Every action button is disabled while a request runs; once it settles,
  // return focus to that button unless the user moved on.
  useBusyFocus(busy !== null, focusRef);
  useBusyFocus(exporting, exportFocusRef);

  // Hidden announcements are not replayed after a language switch; notices
  // and errors are LocalizedMessage state and re-render in the new language.
  useEffect(() => {
    setPreviewAnnouncement(null);
    setReloadAnnouncement(null);
  }, [language]);

  const changeShell = (value: string) => {
    requestToken.current += 1;
    setShell(value);
    setPreview("");
    setReload("");
    setPreviewAnnouncement(null);
    setReloadAnnouncement(null);
    setError(null);
    setCopied(null);
    setCopiedKey(null);
    setCopyError(null);
    setBusy(null);
  };

  const run = async (command: RunKind, trigger?: Element | null) => {
    focusRef.current = { target: resolveBusyTrigger(trigger) };
    const token = ++requestToken.current;
    setBusy(command);
    setError(null);
    setCopied(null);
    setCopiedKey(null);
    setCopyError(null);
    if (command === "generated_preview") setPreviewAnnouncement(null);
    else setReloadAnnouncement(null);
    try {
      const result = String(await tauriInvoke(command, { shell }));
      if (requestToken.current !== token) return;
      if (command === "generated_preview") {
        setPreview(result);
        const announcement = nextStatusAnnouncement(previewSlot.current, latest.t("generated.previewReady"));
        previewSlot.current = announcement.slot;
        setPreviewAnnouncement(announcement.announcement);
      } else {
        setReload(result);
        const announcement = nextStatusAnnouncement(
          reloadSlot.current,
          latest.t("generated.reloadReady", { shell: shellLabel(shell, latest.language()) }),
        );
        reloadSlot.current = announcement.slot;
        setReloadAnnouncement(announcement.announcement);
      }
    } catch (reason) {
      if (requestToken.current === token) {
        setError(localized((lang) => (
          command === "generated_preview"
            ? generatedPreviewErrorMessage(reason, lang)
            : String(reason)
        )));
      }
    } finally {
      if (requestToken.current === token) setBusy(null);
    }
  };

  const runSync = async (trigger?: Element | null) => {
    focusRef.current = { target: resolveBusyTrigger(trigger) };
    const token = ++requestToken.current;
    setBusy("sync_aliases");
    setSyncError(null);
    setSyncMessage(null);
    setCopied(null);
    setCopiedKey(null);
    setCopyError(null);
    try {
      const result = normalizeSyncRun(await tauriInvoke("sync_aliases", syncAliasesArgs()));
      if (requestToken.current !== token) return;
      setSyncRun(result);
      if (result.results.length === 0) {
        setSyncMessage(localized((_lang, translate) => translate("generated.syncNoShells")));
      } else if (result.failed) {
        setSyncMessage(localized((_lang, translate) => translate("generated.syncFailed")));
      } else {
        const revision = result.revision;
        setSyncMessage(localized((_lang, translate) => translate("generated.syncComplete", { revision })));
      }
      // The selected shell's preview is stale after a sync.
      setPreview("");
      setPreviewAnnouncement(null);
      setError(null);
    } catch (reason) {
      if (requestToken.current !== token) return;
      setSyncRun(null);
      setSyncError(localized((lang, translate) => translate("generated.syncError", { error: syncErrorMessage(reason, lang) })));
    } finally {
      if (requestToken.current === token) {
        setBusy((current) => (current === "sync_aliases" ? null : current));
      }
    }
  };

  // Export opens the native save dialog in Rust (same JSON/TOML format as the
  // CLI). Sensitive environment variables are omitted by the core exporter.
  const exportAliases = async (trigger?: Element | null) => {
    if (exporting) return;
    exportFocusRef.current = { target: resolveBusyTrigger(trigger) };
    setExporting(true);
    setExportNotice(null);
    setExportError(null);
    try {
      const raw = await tauriInvoke("export_aliases");
      const source = raw && typeof raw === "object" ? raw as { path?: unknown; count?: unknown } : null;
      if (source && typeof source.path === "string") {
        const path = source.path;
        const count = typeof source.count === "number" && Number.isFinite(source.count) ? source.count : 0;
        setExportNotice(localized((_lang, translate) => translate(
          count === 1 ? "generated.exportedOne" : "generated.exportedMany",
          { count, path },
        )));
      }
    } catch (reason) {
      setExportError(localized((_lang, translate) => translate("generated.exportFailed", { error: String(reason) })));
    } finally {
      setExporting(false);
    }
  };

  const copy = async (text: string, label: () => string, key: string) => {
    setError(null);
    setCopyError(null);
    setCopied(null);
    setCopiedKey(key);
    try {
      await copyToClipboard(text, latest.language());
      setCopiedKey(key);
      setCopied(localized((_lang, translate) => translate("generated.copied", { label: label() })));
    } catch (reason) {
      setCopiedKey(key);
      setCopied(null);
      setCopyError(localized((_lang, translate) => translate("generated.copyFailed", { label: label(), error: String(reason) })));
    }
  };
  const copyFeedback = (key: string) => (
    <>
      {copiedKey === key && copyError && <span className="form-error" role="alert">{copyError.render(language, t)}</span>}
      {copiedKey === key && copied && <span className="hint" role="status">{copied.render(language, t)}</span>}
    </>
  );

  return (
    <section className="panel" aria-labelledby="generated-title">
      <h2 id="generated-title">{t("generated.title")}</h2>
      <p className="hint">{t("generated.hint")}</p>
      <p className="hint" title={reloadHover(language)}>
        {t("generated.reloadExplanation")}
      </p>

      <label className="field">
        <span>{t("generated.shell")}</span>
        <select value={shell} onChange={(event) => changeShell(event.target.value)}>
          {SHELLS.map((value) => <option key={value} value={value}>{shellLabel(value, language)}</option>)}
        </select>
      </label>

      <div className="form-actions">
        <button type="button" className="btn-primary" onClick={(event) => void runSync(event.currentTarget)} disabled={busy !== null}>
          {busy === "sync_aliases" ? t("generated.syncing") : t("generated.syncNow")}
        </button>
        <button type="button" onClick={(event) => void run("generated_preview", event.currentTarget)} disabled={busy !== null}>
          {busy === "generated_preview" ? t("common.loading") : t("generated.showFile")}
        </button>
        <button
          type="button"
          onClick={(event) => void run("reload_command", event.currentTarget)}
          disabled={busy !== null}
          title={reloadHover(language)}
        >
          {busy === "reload_command" ? t("common.loading") : t("generated.showReload")}
        </button>
      </div>

      <p className="visually-hidden" role="status" data-testid="generated-preview-status">
        {previewAnnouncement?.slot === 0 ? previewAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="generated-preview-status-alt">
        {previewAnnouncement?.slot === 1 ? previewAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="generated-reload-status">
        {reloadAnnouncement?.slot === 0 ? reloadAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="generated-reload-status-alt">
        {reloadAnnouncement?.slot === 1 ? reloadAnnouncement.text : ""}
      </p>

      {syncMessage && <p className={syncRun?.failed ? "form-error" : "hint"} role="status">{syncMessage.render(language, t)}</p>}
      {syncError && <p className="form-error" role="alert">{syncError.render(language, t)}</p>}
      {error && <p className="form-error" role="alert">{error.render(language, t)}</p>}

      {syncRun && syncRun.results.length > 0 && (
        <div className="sync-results">
          <p className="hint" title={reloadHover(language)}>{t("generated.reloadRequired")}</p>
          <ul className="sync-result-list">
            {syncRun.results.map((result) => (
              <li className={`sync-result sync-result-${result.status}`} key={result.shell} data-testid={`sync-result-${result.shell}`}>
                <div className="sync-result-header">
                  <strong>{shellLabel(result.shell, language)}</strong>
                  <span className={result.status === "ok" ? "badge badge-ok" : "badge badge-warn"}>
                    {result.status === "ok" ? t("generated.statusOk") : t("generated.statusFailed")}
                  </span>
                </div>
                {result.error_code && (
                  <p className="form-error" role="alert">
                    {syncFailureMessage(result.error_code, language, result.error)}
                  </p>
                )}
                {result.error && (
                  <details className="sync-error-detail">
                    <summary>{t("generated.errorDetails")}</summary>
                    <pre className="code-block">{result.error}</pre>
                  </details>
                )}
                {result.status !== "failed" && result.generated_path && (
                  <p className="hint">{t("generated.generatedPath", { path: result.generated_path })}</p>
                )}
                {showsSyncReloadCommand(result) && (
                  <>
                    <p className="reload-command-label">{reloadCommandLabel(result.shell, language)}</p>
                    <pre className="code-block" title={reloadHover(language)}>{result.reload_command}</pre>
                    <p className="hint">{reloadCommandExplanation(result.shell, language)}</p>
                    <span className="copy-feedback">
                      <button
                        type="button"
                        onClick={() => void copy(result.reload_command, () => reloadCommandLabel(result.shell, latest.language()), `shell-${result.shell}`)}
                        aria-label={t("generated.copySyncResultAria", { shell: shellLabel(result.shell, language) })}
                      >
                        {t("common.copy")}
                      </button>
                      {copyFeedback(`shell-${result.shell}`)}
                    </span>
                  </>
                )}
                {!result.loader_installed && (
                  <p className="hint warning">
                    {result.loader_error_code
                      ? t("generated.loaderError", {
                          error: loaderErrorMessage(result.loader_error_code, language),
                        })
                      : t("generated.loaderMissing")}
                  </p>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}

      {preview && (
        <div className="preview-snippet">
          <div className="preview-header">
            <h3>{t("generated.previewTitle")}</h3>
            <span className="copy-feedback">
              <button
                type="button"
                onClick={() => void copy(preview, () => latest.t("generated.maskedPreviewLabel"), "preview")}
                aria-label={t("generated.copyPreviewAria")}
              >{t("common.copy")}</button>
              {copyFeedback("preview")}
            </span>
          </div>
          <p className="hint preview-masked-note" data-testid="generated-preview-masked">
            {t("generated.previewMasked")}
          </p>
          <pre className="code-block">{preview}</pre>
        </div>
      )}

      <div className="export-block">
        <h3>{t("generated.exportTitle")}</h3>
        <p className="hint">{t("generated.exportHint")}</p>
        <div className="form-actions">
          <button
            type="button"
            onClick={(event) => void exportAliases(event.currentTarget)}
            disabled={busy !== null || exporting}
            aria-busy={exporting || undefined}
          >
            {exporting ? t("generated.exporting") : t("generated.export")}
          </button>
        </div>
        {exportNotice && <p className="hint" role="status" data-testid="export-notice">{exportNotice.render(language, t)}</p>}
        {exportError && <p className="form-error" role="alert">{exportError.render(language, t)}</p>}
      </div>

      {reload && (
        <div className="preview-snippet">
          <div className="preview-header">
            <h3>{t("generated.reloadTitle")}</h3>
            <span className="copy-feedback">
              <button
                type="button"
                onClick={() => void copy(reload, () => reloadCommandLabel(shell, latest.language()), "reload")}
                aria-label={t("generated.copyReloadAria", { shell: shellLabel(shell, language) })}
              >{t("common.copy")}</button>
              {copyFeedback("reload")}
            </span>
          </div>
          <p className="reload-command-label">{reloadCommandLabel(shell, language)}</p>
          <pre className="code-block" title={reloadHover(language)}>{reload}</pre>
          <p className="hint">{reloadCommandExplanation(shell, language)}</p>
        </div>
      )}
    </section>
  );
}

export default GeneratedFilePanel;
