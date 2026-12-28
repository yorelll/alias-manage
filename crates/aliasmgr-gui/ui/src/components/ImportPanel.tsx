import { useEffect, useReducer, useRef, useState } from "react";
import type { ChangeEvent } from "react";
import type { ImportReport, ImportSkipEntry, LocalizedMessage } from "../lib";
import {
  EMPTY_IMPORT_SELECTION,
  autoSyncNotice,
  importContentArgs,
  importFailureMessage,
  importReportView,
  isImportableFilename,
  isTauriRuntime,
  localized,
  normalizeImportReport,
  normalizePickedImportFile,
  pickedImportErrorMessage,
  reduceImportSelection,
  resolveBusyTrigger,
  tauriInvoke,
  warningCountLabel,
} from "../lib";
import { useI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Alert } from "./Alert";
import { Badge } from "./Badge";
import { Icon } from "./Icon";
import { Modal, ModalFooter, ModalHeader } from "./Modal";

function ReportList({ title, items }: { title: string; items: string[] }) {
  const { t } = useI18n();
  return (
    <div className="report-card">
      <h3>{title} ({items.length})</h3>
      {items.length > 0
        ? <ul>{items.map((item, index) => <li key={`${item}-${index}`}>{item}</li>)}</ul>
        : <p className="hint">{t("common.none")}</p>}
    </div>
  );
}

function SkipList({ entries }: { entries: ImportSkipEntry[] }) {
  const { t } = useI18n();
  return (
    <div className="report-card">
      <h3>{t("import.skipped")} ({entries.length})</h3>
      {entries.length > 0
        ? (
          <ul>
            {entries.map((entry, index) => (
              <li key={`${entry.name}-${index}`}>
                <strong>{entry.name}</strong>
                {entry.reason && <span> — {entry.reason}</span>}
              </li>
            ))}
          </ul>
        )
        : <p className="hint">{t("common.none")}</p>}
    </div>
  );
}

export function ImportPanel({ onImported, onClose }: { onImported?: () => void; onClose: () => void }) {
  const { language, t } = useI18n();
  const [selection, dispatchSelection] = useReducer(reduceImportSelection, EMPTY_IMPORT_SELECTION);
  const { file, report, confirmed } = selection;
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [errorDetail, setErrorDetail] = useState<string | null>(null);
  const [busy, setBusy] = useState<"preview" | "confirm" | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const chooseButtonRef = useRef<HTMLButtonElement | null>(null);
  const confirmButtonRef = useRef<HTMLButtonElement | null>(null);
  const summaryRef = useRef<HTMLParagraphElement | null>(null);
  const errorRef = useRef<HTMLParagraphElement | null>(null);
  const focusRef = useRef<BusyFocusRequest | null>(null);
  const requestToken = useRef(0);

  // Preview/import disable their controls while running; once finished,
  // return focus to the trigger or land on the summary/error result.
  useBusyFocus(busy !== null, focusRef);

  const reset = () => {
    requestToken.current += 1;
    dispatchSelection({ type: "reset" });
    setError(null);
    setErrorDetail(null);
    setBusy(null);
    if (inputRef.current) inputRef.current.value = "";
  };

  const close = () => {
    // Confirm is an in-flight write and cannot be cancelled; picking/previewing
    // can: reset() bumps the request token so a late preview response is ignored.
    if (busy === "confirm") return;
    reset();
    onClose();
  };

  const showFailure = (reason: unknown) => {
    const primary = importFailureMessage(reason, language);
    setError(localized((lang) => importFailureMessage(reason, lang).text));
    setErrorDetail(primary.detail);
  };

  // Both the native Rust dialog and the browser file input converge here so
  // validation, preview invocation and error display stay identical. The
  // previous report/confirmation is only cleared once a new file is accepted.
  const previewPickedFile = async (name: string, content: string, token: number) => {
    try {
      if (!isImportableFilename(name)) {
        dispatchSelection({ type: "reset" });
        setError(localized((_lang, translate) => translate("import.invalidFileNamed", { name })));
        setErrorDetail(null);
        return;
      }
      dispatchSelection({ type: "preview-start", file: { name, content } });
      setError(null);
      setErrorDetail(null);
      const result = await tauriInvoke("import_preview_content", importContentArgs(content, name));
      if (requestToken.current !== token) return;
      dispatchSelection({ type: "preview-success", report: normalizeImportReport(result) });
    } catch (reason) {
      if (requestToken.current === token) {
        dispatchSelection({ type: "preview-failed" });
        showFailure(reason);
      }
    } finally {
      if (requestToken.current === token) setBusy(null);
    }
  };

  // Fallback for a plain browser (no Tauri runtime): the hidden file input
  // still works natively there.
  const selectFile = async (event: ChangeEvent<HTMLInputElement>) => {
    const selected = event.target.files?.[0];
    if (!selected) return;
    const token = ++requestToken.current;
    if (!isImportableFilename(selected.name)) {
      dispatchSelection({ type: "reset" });
      setError(localized((_lang, translate) => translate("import.invalidFileNamed", { name: selected.name })));
      setErrorDetail(null);
      setBusy(null);
      event.target.value = "";
      return;
    }
    focusRef.current = {
      target: null,
      fallback: () => summaryRef.current ?? errorRef.current ?? confirmButtonRef.current,
    };
    setBusy("preview");
    let content: string;
    try {
      content = await selected.text();
    } catch (reason) {
      if (requestToken.current === token) {
        dispatchSelection({ type: "reset" });
        setError(localized((_lang, translate) => translate("import.unreadableNamed", { name: selected.name })));
        setErrorDetail(String(reason));
        setBusy(null);
      }
      return;
    }
    if (requestToken.current !== token) return;
    await previewPickedFile(selected.name, content, token);
  };

  // Inside Tauri, WebView2 does not open a file chooser for a hidden
  // <input type=file>.click(); ask the Rust side to show the native system
  // dialog and read the chosen .json/.toml file instead.
  const chooseFile = async () => {
    if (!isTauriRuntime()) {
      inputRef.current?.click();
      return;
    }
    if (busy) return;
    const token = ++requestToken.current;
    // Keep the existing file/report/confirmation untouched until the dialog
    // actually returns a file: cancelling must be side-effect free.
    focusRef.current = {
      target: chooseButtonRef.current,
      fallback: () => summaryRef.current ?? errorRef.current ?? chooseButtonRef.current,
    };
    setBusy("preview");
    try {
      const picked = normalizePickedImportFile(await tauriInvoke("import_pick_file"));
      if (requestToken.current !== token) return;
      if (!picked) {
        setBusy(null);
        return;
      }
      await previewPickedFile(picked.name, picked.content, token);
    } catch (reason) {
      if (requestToken.current === token) {
        // No new file was accepted: clear the stale file and preview together
        // so old file stats cannot outlive the cleared report.
        dispatchSelection({ type: "reset" });
        setError(localized((lang) => pickedImportErrorMessage(reason, lang)));
        setErrorDetail(null);
        setBusy(null);
      }
    }
  };

  const confirm = async () => {
    if (!file || !report || busy) return;
    focusRef.current = {
      target: resolveBusyTrigger(confirmButtonRef.current),
      fallback: () => summaryRef.current ?? errorRef.current,
    };
    const token = ++requestToken.current;
    setBusy("confirm");
    setError(null);
    setErrorDetail(null);
    try {
      const result = await tauriInvoke("import_confirm_content", importContentArgs(file.content, file.name));
      if (requestToken.current !== token) return;
      dispatchSelection({ type: "confirmed", report: normalizeImportReport(result) });
      onImported?.();
    } catch (reason) {
      if (requestToken.current === token) showFailure(reason);
    } finally {
      if (requestToken.current === token) setBusy(null);
    }
  };

  const reportView = report ? importReportView(report, language) : null;
  const counts = reportView?.counts ?? null;
  const syncNotice = report && confirmed ? autoSyncNotice(report.auto_sync, language, "import") : null;
  const step = confirmed ? 2 : report ? 1 : 0;
  const totalItems = counts ? counts.imported + counts.skipped + counts.unsupported : 0;

  // When a preview succeeds the review step appears; keep keyboard focus on
  // the summary so the result is announced in the new step.
  useEffect(() => {
    if (report && !confirmed) summaryRef.current?.focus({ preventScroll: true });
  }, [report, confirmed]);

  return (
    <Modal
      labelledBy="import-dialog-title"
      describedBy="import-dialog-desc"
      size="md"
      busy={busy !== null}
      initialFocusRef={chooseButtonRef}
      onRequestClose={close}
      testId="import-dialog"
      className="import-dialog"
    >
      <ModalHeader
        id="import-dialog-title"
        title={t("import.dialogTitle")}
        description={t("import.dialogSubtitle")}
        descriptionId="import-dialog-desc"
        closeLabel={t("common.close")}
        onClose={close}
        busy={busy !== null}
      />
      <div className="modal-body">
        <ol className="step-indicator" aria-label={t("import.stepsAria")}>
          {[t("import.stepChoose"), t("import.stepReview"), t("import.stepDone")].map((label, index) => (
            <li
              key={label}
              className={`step${index === step ? " is-current" : ""}${index < step ? " is-done" : ""}`}
              aria-current={index === step ? "step" : undefined}
            >
              <span className="step-number" aria-hidden="true">{index < step ? <Icon name="check" size={12} /> : index + 1}</span>
              <span>{label}</span>
            </li>
          ))}
        </ol>

        {step === 0 && (
          <div className="import-choose">
            <div className="field file-picker">
              <span className="field-label" id="import-file-label">{t("import.fileLabel")}</span>
              <p className="hint">{t("import.dropHint")}</p>
              <div className="file-picker-control">
                {/* In Tauri the button asks Rust for the native dialog (WebView2
                    does not open a chooser for this hidden input); the hidden input
                    stays as the browser fallback and keeps the existing test/handler
                    path for environments without Tauri. The button itself is the
                    focusable, labeled control for keyboard, screen readers and UIA. */}
                <input
                  ref={inputRef}
                  id="import-file-input"
                  name="import-file"
                  className="visually-hidden"
                  type="file"
                  accept=".json,.toml"
                  tabIndex={-1}
                  aria-hidden="true"
                  aria-describedby="import-file-label import-file-name"
                  onChange={(event) => void selectFile(event)}
                  disabled={busy !== null}
                />
                <button
                  ref={chooseButtonRef}
                  id="import-file-choose"
                  type="button"
                  className={`btn-secondary file-picker-button${busy !== null ? " is-disabled" : ""}`}
                  onClick={() => void chooseFile()}
                  disabled={busy !== null}
                  aria-describedby="import-file-label import-file-name"
                >
                  <Icon name="upload" size={16} />
                  <span>{t("import.chooseFile")}</span>
                </button>
                <span id="import-file-name" className="file-picker-name" data-testid="import-file-name">
                  {file ? file.name : t("import.noFile")}
                </span>
              </div>
            </div>
            {file && (
              <p className="hint" role="status">
                {t("import.fileStats", { name: file.name, count: file.content.length })}
              </p>
            )}
            {busy && (
              <p role="status" className="import-busy">
                {busy === "confirm" ? t("import.importing") : t("import.reading")}
              </p>
            )}
            {error && (
              <Alert tone="danger" title={t("import.invalidTitle")} testId="import-error">
                <p ref={errorRef} tabIndex={-1}>{error.render(language, t)}</p>
              </Alert>
            )}
          </div>
        )}

        {error && step !== 0 && (
          <Alert tone="danger" title={t("import.invalidTitle")} testId="import-error">
            <p ref={errorRef} tabIndex={-1}>{error.render(language, t)}</p>
          </Alert>
        )}
        {error && errorDetail && (
          <details className="import-error-detail">
            <summary>{t("import.technicalDetail")}</summary>
            <pre className="code-block">{errorDetail}</pre>
          </details>
        )}

        {report && counts && step > 0 && (
          <div className="import-report">
            <div className="import-report-head">
              <p ref={summaryRef} role="status" className="import-summary" tabIndex={-1}>
                {confirmed
                  ? t("import.doneTitle", { imported: counts.imported, total: totalItems })
                  : t("import.readyToImport", { imported: counts.imported, total: totalItems })}
              </p>
              <p className="visually-hidden">
                {t(confirmed ? "import.summaryComplete" : "import.summary", {
                  status: t(confirmed ? "import.complete" : "import.previewOnly"),
                  imported: counts.imported,
                  skipped: counts.skipped,
                  warnings: warningCountLabel(counts.warnings, language),
                  unsupported: counts.unsupported,
                })}
              </p>
            </div>
            <ul className="stat-chips" aria-label={t("import.dialogTitle")}>
              <li><Badge tone="success" icon="circle-check">{t("import.importedCount", { count: counts.imported })}</Badge></li>
              <li><Badge tone="neutral" icon="circle-x">{t("import.skippedCount", { count: counts.skipped })}</Badge></li>
              <li><Badge tone={counts.warnings > 0 ? "warning" : "neutral"} icon="alert-triangle">{t("import.warningsCount", { count: counts.warnings })}</Badge></li>
              <li><Badge tone="neutral" icon="info">{t("import.unsupportedCount", { count: counts.unsupported })}</Badge></li>
            </ul>
            {!confirmed && counts.imported === 0 && (
              <p className="hint warning" data-testid="import-nothing-to-import">
                {t("import.nothingToImport")}
              </p>
            )}
            <div className="report-grid">
              <ReportList title={t("import.imported")} items={report.imported} />
              <SkipList entries={reportView?.entries ?? []} />
              <ReportList title={t("import.warnings")} items={reportView?.warnings ?? []} />
              <ReportList title={t("import.unsupported")} items={report.unsupported} />
            </div>
          </div>
        )}

        {syncNotice && syncNotice.tone !== "none" && (
          <div
            className={`auto-sync-notice auto-sync-${syncNotice.tone}`}
            role={syncNotice.tone === "warning" ? "alert" : "status"}
            data-testid="auto-sync-notice"
          >
            <p>{syncNotice.text}</p>
            {syncNotice.reloadCommands.length > 0 && (
              <details>
                <summary>{t("autoSync.reloadTitle")}</summary>
                <ul>
                  {syncNotice.reloadCommands.map((command) => (
                    <li key={command}><code>{command}</code></li>
                  ))}
                </ul>
              </details>
            )}
          </div>
        )}
      </div>

      <ModalFooter>
        {step < 2 ? (
          <>
            <button type="button" className="btn-secondary" onClick={close} disabled={busy === "confirm"}>
              {t("common.cancel")}
            </button>
            {step === 1 && (
              <button
                ref={confirmButtonRef}
                type="button"
                className="btn-primary"
                onClick={() => void confirm()}
                disabled={!report || confirmed || busy !== null || !counts || counts.imported === 0}
                aria-busy={busy === "confirm"}
              >
                {busy === "confirm"
                  ? t("import.importingShort")
                  : t("import.importButton", { count: counts?.imported ?? 0 })}
              </button>
            )}
          </>
        ) : (
          <button type="button" className="btn-primary" onClick={close}>
            {t("common.done")}
          </button>
        )}
      </ModalFooter>
    </Modal>
  );
}

export default ImportPanel;
