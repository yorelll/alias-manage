import { useRef, useState } from "react";
import type { LocalizedMessage } from "../lib";
import { localized, tauriInvoke } from "../lib";
import { useI18n } from "../language";
import { Alert } from "./Alert";
import { Icon } from "./Icon";
import { InfoTip } from "./InfoTip";
import { Modal, ModalFooter, ModalHeader } from "./Modal";
import { useToast } from "./Toast";

/**
 * Export dialog: the Rust side opens the native save dialog (same JSON/TOML
 * format as the CLI); sensitive environment variables are omitted by core.
 * Cancel leaves everything untouched; success reports through a toast.
 */
export function ExportDialog({ onClose }: { onClose: () => void }) {
  const { language, t } = useI18n();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const confirmRef = useRef<HTMLButtonElement | null>(null);

  const exportAliases = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const raw = await tauriInvoke("export_aliases");
      const source = raw && typeof raw === "object" ? raw as { path?: unknown; count?: unknown } : null;
      if (source && typeof source.path === "string") {
        const path = source.path;
        const count = typeof source.count === "number" && Number.isFinite(source.count) ? source.count : 0;
        toast.push({
          tone: "success",
          message: localized((_lang, translate) => translate(
            count === 1 ? "export.doneToastOne" : "export.doneToastMany",
            { count, path },
          )),
        });
      }
      onClose();
    } catch (reason) {
      setError(localized((_lang, translate) => translate("export.failed", { error: String(reason) })));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      labelledBy="export-dialog-title"
      describedBy="export-dialog-desc"
      size="sm"
      busy={busy}
      initialFocusRef={confirmRef}
      onRequestClose={onClose}
      testId="export-dialog"
      className="export-dialog"
    >
      <ModalHeader
        id="export-dialog-title"
        title={t("export.dialogTitle")}
        description={t("export.dialogSubtitle")}
        descriptionId="export-dialog-desc"
        closeLabel={t("export.closeAria")}
        onClose={onClose}
        busy={busy}
      />
      <div className="modal-body">
        <p>{t("export.summary")}</p>
        <p className="hint export-secrets">
          <Icon name="shield" size={14} />
          <span>{t("export.secretsNote")}</span>
          <InfoTip label={t("export.secretsNote")} text={t("export.secretsDetail")} />
        </p>
        {error && <Alert tone="danger">{error.render(language, t)}</Alert>}
      </div>
      <ModalFooter>
        <button type="button" className="btn-secondary" onClick={onClose} disabled={busy}>
          {t("common.cancel")}
        </button>
        <button
          ref={confirmRef}
          type="button"
          className="btn-primary"
          onClick={() => void exportAliases()}
          disabled={busy}
          aria-busy={busy || undefined}
        >
          <Icon name="download" size={14} />
          <span>{busy ? t("export.exporting") : t("export.confirm")}</span>
        </button>
      </ModalFooter>
    </Modal>
  );
}

export default ExportDialog;
