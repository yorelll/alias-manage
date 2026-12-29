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
  shellCountLabel,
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
import { Alert } from "./Alert";
import { Badge } from "./Badge";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icon";
import { InfoTip } from "./InfoTip";

type RunKind = "generated_preview" | "reload_command" | "sync_aliases";

/**
 * Sync page: one primary "Sync now" action, per-shell result cards, the
 * generated-file preview and the reload command. Import and Export live in
 * their own dialogs (Aliases toolbar / Settings → Data & backup).
 */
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
  const [syncRun, setSyncRun] = useState<SyncRun | null>(null);
  const [syncMessage, setSyncMessage] = useState<LocalizedMessage | null>(null);
  const [syncError, setSyncError] = useState<LocalizedMessage | null>(null);
  const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [reloadAnnouncement, setReloadAnnouncement] = useState<StatusAnnouncement | null>(null);
  const requestToken = useRef(0);
  const previewSlot = useRef<0 | 1>(0);
  const reloadSlot = useRef<0 | 1>(0);
  const focusRef = useRef<BusyFocusRequest | null>(null);

  // Every action button is disabled while a request runs; once it settles,
  // return focus to that button unless the user moved on.
  useBusyFocus(busy !== null, focusRef);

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
        setSyncMessage(localized((_lang, translate) => translate("generated.syncComplete", {
          shells: shellCountLabel(result.results.length, _lang),
          revision,
        })));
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

  const syncCards = (
      <div className="sync-cards">
        <section className="sync-card" aria-labelledby="sync-generated-file-title">
          <div className="sync-card-head">
            <h3 id="sync-generated-file-title"><Icon name="file-text" size={15} /> {t("sync.generatedCard")}</h3>
            <button type="button" className="btn-secondary btn-sm" onClick={(event) => void run("generated_preview", event.currentTarget)} disabled={busy !== null}>
              <Icon name="eye" size={14} />
              <span>{busy === "generated_preview" ? t("common.loading") : t("generated.showFile")}</span>
            </button>
          </div>
          <p className="hint">{t("sync.generatedCardHint")}</p>
          {preview ? (
            <div className="preview-snippet">
              <div className="preview-header">
                <h4>{t("generated.previewTitle")}</h4>
                <span className="copy-feedback">
                  <button
                    type="button"
                    className="btn-secondary btn-sm"
                    onClick={() => void copy(preview, () => latest.t("generated.maskedPreviewLabel"), "preview")}
                    aria-label={t("generated.copyPreviewAria")}
                  >
                    <Icon name="copy" size={14} />
                    <span>{t("common.copy")}</span>
                  </button>
                  {copyFeedback("preview")}
                </span>
              </div>
              <p className="hint preview-masked-note" data-testid="generated-preview-masked">
                {t("generated.previewMasked")}
              </p>
              <pre className="code-block">{preview}</pre>
            </div>
          ) : (
            <EmptyState icon="file-text" title={t("generated.previewTitle")} description={t("generated.previewEmpty")} />
          )}
        </section>

        <section className="sync-card" aria-labelledby="sync-reload-title">
          <div className="sync-card-head">
            <h3 id="sync-reload-title"><Icon name="rotate" size={15} /> {t("sync.reloadCard")}</h3>
            <button type="button" className="btn-secondary btn-sm" onClick={(event) => void run("reload_command", event.currentTarget)} disabled={busy !== null} title={reloadHover(language)}>
              <Icon name="terminal" size={14} />
              <span>{busy === "reload_command" ? t("common.loading") : t("generated.showReload")}</span>
            </button>
          </div>
          <p className="hint" title={reloadHover(language)}>{t("generated.reloadCardHint")}</p>
          {reload ? (
            <div className="preview-snippet">
              <div className="preview-header">
                <h4>{t("generated.reloadTitle")}</h4>
                <span className="copy-feedback">
                  <button
                    type="button"
                    className="btn-secondary btn-sm"
                    onClick={() => void copy(reload, () => reloadCommandLabel(shell, latest.language()), "reload")}
                    aria-label={t("generated.copyReloadAria", { shell: shellLabel(shell, language) })}
                  >
                    <Icon name="copy" size={14} />
                    <span>{t("common.copy")}</span>
                  </button>
                  {copyFeedback("reload")}
                </span>
              </div>
              <p className="reload-command-label">{reloadCommandLabel(shell, language)}</p>
              <pre className="code-block" title={reloadHover(language)}>{reload}</pre>
              <p className="hint">{reloadCommandExplanation(shell, language)}</p>
            </div>
          ) : (
            <EmptyState icon="terminal" title={t("generated.reloadEmptyTitle")} description={reloadCommandLabel(shell, language)} />
          )}
        </section>
      </div>
  );
  const hasSyncResults = Boolean(syncRun && syncRun.results.length > 0);

  return (
    <section className="panel sync-panel" aria-labelledby="generated-title" data-testid="sync-panel">
      <div className="sync-toolbar">
        <div className="sync-toolbar-main">
          <label className="field field-inline">
            <span className="field-label">{t("generated.shell")}</span>
            <select value={shell} onChange={(event) => changeShell(event.target.value)} disabled={busy !== null}>
              {SHELLS.map((value) => <option key={value} value={value}>{shellLabel(value, language)}</option>)}
            </select>
          </label>
          <button type="button" className="btn-primary" onClick={(event) => void runSync(event.currentTarget)} disabled={busy !== null} aria-busy={busy === "sync_aliases" || undefined}>
            <Icon name="refresh" size={15} />
            <span>{busy === "sync_aliases" ? t("generated.syncing") : t("generated.syncNow")}</span>
          </button>
        </div>
        <InfoTip label={t("sync.howItWorks")} testId="sync-how-it-works">
          <strong>{t("sync.howItWorks")}</strong>
          <span>{t("sync.howItWorksBody")}</span>
          <span>{t("generated.reloadExplanation")}</span>
        </InfoTip>
      </div>
      <h2 id="generated-title" className="visually-hidden">{t("sync.statusTitle")}</h2>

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

      {syncMessage && (
        <p className={syncRun?.failed ? "form-error" : "sync-status-line"} role="status">
          {syncRun?.failed ? <Icon name="alert-triangle" size={14} /> : <Icon name="circle-check" size={14} />}
          <span>{syncMessage.render(language, t)}</span>
        </p>
      )}
      {syncError && <Alert tone="danger">{syncError.render(language, t)}</Alert>}
      {error && <Alert tone="danger">{error.render(language, t)}</Alert>}

      {syncRun && syncRun.results.length > 0 && (
        <div className="sync-results">
          {syncRun.results.some(showsSyncReloadCommand) && (
            <p className="hint sync-reload-hint">{t("generated.reloadRequired")}</p>
          )}
          <ul className="sync-result-list">
            {syncRun.results.map((result) => (
              <li className={`sync-result sync-result-${result.status}`} key={result.shell} data-testid={`sync-result-${result.shell}`}>
                <div className="sync-result-header">
                  <Icon name="terminal" size={15} />
                  <strong>{shellLabel(result.shell, language)}</strong>
                  {result.status === "ok"
                    ? <Badge tone="success" icon="circle-check">{t("generated.statusOk")}</Badge>
                    : <Badge tone="danger" icon="circle-x">{t("generated.statusFailed")}</Badge>}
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
                  <div className="reload-inline">
                    <p className="reload-command-label">{t("generated.reloadTitle")}</p>
                    <pre className="code-block" title={reloadHover(language)}>{result.reload_command}</pre>
                    <span className="copy-feedback">
                      <button
                        type="button"
                        className="btn-secondary btn-sm"
                        onClick={() => void copy(result.reload_command, () => reloadCommandLabel(result.shell, latest.language()), `shell-${result.shell}`)}
                        aria-label={t("generated.copySyncResultAria", { shell: shellLabel(result.shell, language) })}
                      >
                        <Icon name="copy" size={14} />
                        <span>{t("common.copy")}</span>
                      </button>
                      {copyFeedback(`shell-${result.shell}`)}
                    </span>
                  </div>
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


      {hasSyncResults ? (
        <details className="sync-more">
          <summary>{t("sync.moreTools")}</summary>
          {syncCards}
        </details>
      ) : (
        syncCards
      )}
    </section>
  );
}

export default GeneratedFilePanel;
