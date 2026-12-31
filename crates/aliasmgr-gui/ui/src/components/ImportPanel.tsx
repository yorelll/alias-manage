import { useEffect, useReducer, useRef, useState } from "react";
import type { ChangeEvent, DragEvent } from "react";
import type { ImportReport, LocalizedMessage } from "../lib";
import {
  EMPTY_IMPORT_SELECTION,
  autoSyncNotice,
  autoSyncToastText,
  importContentArgs,
  importFailureMessage,
  importItemTotal,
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
import type { BadgeTone } from "./Badge";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { Modal, ModalFooter, ModalHeader } from "./Modal";

type ImportRowStatus = "imported" | "skipped" | "warning" | "unsupported";
type ImportFilter = "all" | ImportRowStatus;
interface ImportRow {
  key: string;
  name: string;
  status: ImportRowStatus;
  reason: string;
}

const CHIP_LABEL_KEY = {
  imported: "import.importedCount",
  skipped: "import.skippedCount",
  warning: "import.warningsCount",
  unsupported: "import.unsupportedCount",
} as const;

const ROW_STATUS: Record<ImportRowStatus, { tone: BadgeTone; icon: IconName; labelKey: "import.imported" | "import.skipped" | "import.statusWarning" | "import.unsupported" }> = {
  imported: { tone: "success", icon: "circle-check", labelKey: "import.imported" },
  skipped: { tone: "neutral", icon: "circle-x", labelKey: "import.skipped" },
  warning: { tone: "warning", icon: "alert-triangle", labelKey: "import.statusWarning" },
  unsupported: { tone: "neutral", icon: "info", labelKey: "import.unsupported" },
};

export function ImportPanel({ onImported, onClose }: { onImported?: () => void; onClose: () => void }) {
  const { language, t } = useI18n();
  const [selection, dispatchSelection] = useReducer(reduceImportSelection, EMPTY_IMPORT_SELECTION);
  const { file, report, confirmed } = selection;
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [errorDetail, setErrorDetail] = useState<string | null>(null);
  const [busy, setBusy] = useState<"picking" | "preview" | "confirm" | null>(null);
  const [filter, setFilter] = useState<ImportFilter>("all");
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

  // Browser drag-and-drop on the dropzone mirrors the file input path.
  const previewDroppedFile = async (dropped: File) => {
    if (busy) return;
    const token = ++requestToken.current;
    if (!isImportableFilename(dropped.name)) {
      dispatchSelection({ type: "reset" });
      setError(localized((_lang, translate) => translate("import.invalidFileNamed", { name: dropped.name })));
      setErrorDetail(null);
      return;
    }
    focusRef.current = {
      target: null,
      fallback: () => summaryRef.current ?? errorRef.current ?? confirmButtonRef.current,
    };
    setBusy("preview");
    setError(null);
    setErrorDetail(null);
    try {
      const content = await dropped.text();
      if (requestToken.current !== token) return;
      await previewPickedFile(dropped.name, content, token);
    } catch (reason) {
      if (requestToken.current === token) {
        dispatchSelection({ type: "reset" });
        setError(localized((_lang, translate) => translate("import.unreadableNamed", { name: dropped.name })));
        setErrorDetail(String(reason));
        setBusy(null);
      }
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
    // While the native picker is open nothing is being read yet; only switch
    // to the preview/validation busy state after a file is actually chosen.
    setBusy("picking");
    try {
      const picked = normalizePickedImportFile(await tauriInvoke("import_pick_file"));
      if (requestToken.current !== token) return;
      if (!picked) {
        setBusy(null);
        return;
      }
      setBusy("preview");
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
  // Before the user confirms, rows and chips describe what will happen
  // ("Ready to import"); only the Done step uses the past tense ("Imported").
  const labelKeyFor = (status: ImportRowStatus) =>
    status === "imported" && !confirmed ? "import.ready" as const : ROW_STATUS[status].labelKey;
  const chipKeyFor = (status: ImportRowStatus) =>
    status === "imported" && !confirmed ? "import.readyCount" as const : CHIP_LABEL_KEY[status];
  const totalItems = counts ? importItemTotal(counts) : 0;
  const rows: ImportRow[] = report && reportView
    ? [
        ...report.imported.map((name, index) => ({ key: `imported-${index}`, name, status: "imported" as const, reason: "" })),
        ...(reportView.entries ?? []).map((entry, index) => ({ key: `skipped-${index}`, name: entry.name, status: "skipped" as const, reason: entry.reason ?? "" })),
        ...(reportView.warnings ?? []).map((warning, index) => ({ key: `warning-${index}`, name: warning, status: "warning" as const, reason: "" })),
        ...(reportView.unsupportedEntries ?? []).map((entry, index) => ({ key: `unsupported-${index}`, name: entry.name, status: "unsupported" as const, reason: entry.reason ?? "" })),
      ]
    : [];
  const itemRows = rows.filter((row) => row.status !== "warning");
  const warningRows = rows.filter((row) => row.status === "warning");
  // "All" lists the importable/skipped/unsupported items counted by the summary;
  // independent warnings have their own list and their own filter view.
  const visibleRows = filter === "all" ? itemRows : rows.filter((row) => row.status === filter);
  const countFor = (status: ImportRowStatus) => rows.filter((row) => row.status === status).length;

  // When a preview succeeds or the result arrives, show the summary first:
  // reset the status filter, scroll the dialog body to the top and announce it.
  useEffect(() => {
    if (!report) return;
    setFilter("all");
    const body = summaryRef.current?.closest<HTMLElement>(".modal-body");
    if (body) body.scrollTop = 0;
    summaryRef.current?.focus({ preventScroll: true });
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
            <div
              className="import-dropzone"
              onDragOver={(event: DragEvent<HTMLDivElement>) => event.preventDefault()}
              onDrop={(event: DragEvent<HTMLDivElement>) => {
                event.preventDefault();
                const dropped = event.dataTransfer?.files?.[0];
                if (dropped) void previewDroppedFile(dropped);
              }}
            >
              <Icon name="upload" size={28} className="import-dropzone-icon" />
              <p className="hint import-dropzone-text">{t("import.dropHint")}</p>
              <div className="field file-picker">
                <span className="field-label" id="import-file-label">{t("import.fileLabel")}</span>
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
            </div>
            {file && (
              <p className="hint" role="status">
                {t("import.fileStats", { name: file.name, count: file.content.length })}
              </p>
            )}
            {busy && (
              <p role="status" className="import-busy">
                {busy === "confirm"
                  ? t("import.importing")
                  : busy === "picking"
                    ? t("import.picking")
                    : t("import.reading")}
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
            <ul className="stat-chips" aria-label={t("import.filterAria")}>
              <li>
                <button
                  type="button"
                  className="stat-chip"
                  aria-pressed={filter === "all"}
                  onClick={() => setFilter("all")}
                >
                  <Badge tone={filter === "all" ? "accent" : "neutral"} icon="list">{`${t("import.filterAll")} ${totalItems}`}</Badge>
                </button>
              </li>
              {(["imported", "skipped", "warning", "unsupported"] as const).map((status) => {
                const config = ROW_STATUS[status];
                return (
                  <li key={status}>
                    <button
                      type="button"
                      className="stat-chip"
                      aria-pressed={filter === status}
                      onClick={() => setFilter(filter === status ? "all" : status)}
                    >
                      <Badge tone={status === "warning" && countFor(status) === 0 ? "neutral" : config.tone} icon={config.icon}>
                        {t(chipKeyFor(status), { count: countFor(status) })}
                      </Badge>
                    </button>
                  </li>
                );
              })}
            </ul>
            {!confirmed && counts.imported === 0 && (
              <p className="hint warning" data-testid="import-nothing-to-import">
                {t("import.nothingToImport")}
              </p>
            )}
            {syncNotice && syncNotice.tone !== "none" && (
              <div
                className={`auto-sync-notice auto-sync-${syncNotice.tone}`}
                role={syncNotice.tone === "warning" ? "alert" : "status"}
                data-testid="auto-sync-notice"
              >
                <p>{syncNotice.tone === "ok" ? autoSyncToastText(report.auto_sync, "import", language) : syncNotice.text}</p>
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
            {warningRows.length > 0 && filter !== "warning" && (
              <div className="import-warnings" data-testid="import-warnings">
                <p className="hint import-warnings-title">
                  <Icon name="alert-triangle" size={14} />
                  <span>{t("import.warnings")} ({warningRows.length})</span>
                </p>
                <ul>
                  {warningRows.map((row) => <li key={row.key}>{row.name}</li>)}
                </ul>
              </div>
            )}
            <div className="import-table-wrap">
              <table className="import-table">
                <thead>
                  <tr>
                    <th scope="col">{t("import.columnItem")}</th>
                    <th scope="col">{t("import.columnStatus")}</th>
                    <th scope="col">{t("import.columnReason")}</th>
                  </tr>
                </thead>
                <tbody>
                  {visibleRows.length > 0 ? visibleRows.map((row) => {
                    const config = ROW_STATUS[row.status];
                    return (
                      <tr key={row.key}>
                        <td className="import-row-name">{row.name}</td>
                        <td><Badge tone={config.tone} icon={config.icon}>{t(labelKeyFor(row.status))}</Badge></td>
                        <td className="import-row-reason">{row.reason || "—"}</td>
                      </tr>
                    );
                  }) : (
                    <tr><td colSpan={3} className="hint">{t("common.none")}</td></tr>
                  )}
                </tbody>
              </table>
            </div>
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
