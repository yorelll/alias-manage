import { useRef } from "react";
import type { LoaderActionPlan } from "../lib";
import {
  loaderActionLabel,
  loaderBackupNotice,
  loaderBlockChangeLabel,
  loaderBlockedText,
  loaderBlockStateLabel,
  loaderEnabledIntentLabel,
  loaderSharedCaveat,
  shellLabel,
} from "../lib";
import { useI18n } from "../language";
import { Modal, ModalFooter, ModalHeader } from "./Modal";

interface ShellLoaderDialogProps {
  plan: LoaderActionPlan;
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
  onCancel: () => void;
  /** Control that opened the dialog; focus returns here when it closes. */
  opener?: HTMLElement | null;
}

/**
 * Impact preview and explicit confirmation for a per-shell loader action.
 * Everything shown comes from the shared core plan; nothing is written until
 * the user presses Confirm, and Cancel leaves the profile and config intact.
 * Focus, Escape (gated by busy), background inertness and focus return come
 * from the shared modal primitive.
 */
export function ShellLoaderDialog({
  plan,
  busy,
  error,
  onConfirm,
  onCancel,
  opener,
}: ShellLoaderDialogProps) {
  const { language, t } = useI18n();
  const label = shellLabel(plan.shell, language);
  const titleKey = plan.action === "uninstall"
    ? "shellSetup.loaderAction.titleRemove"
    : "shellSetup.loaderAction.titleInstall";
  const blocked = loaderBlockedText(plan, language);
  const shared = loaderSharedCaveat(plan, language);
  const showCurrentBlock = Boolean(plan.currentBlock) && (plan.action === "uninstall" || plan.blockChange === "replace");
  const showInstallBlock = plan.action === "install_repair" && Boolean(plan.block);
  const cancelRef = useRef<HTMLButtonElement | null>(null);

  return (
    <Modal
      labelledBy="shell-loader-dialog-title"
      busy={busy}
      initialFocusRef={cancelRef}
      onRequestClose={onCancel}
      opener={opener}
      testId="shell-loader-dialog"
      className="shell-loader-dialog"
    >
      <div data-action={plan.action} data-shell={plan.shell}>
        <ModalHeader
          id="shell-loader-dialog-title"
          title={`${t(titleKey)} — ${label}`}
          closeLabel={t("common.close")}
          onClose={onCancel}
          busy={busy}
        />
        <div className="modal-body">
          <p className="hint">{t("shellSetup.loaderAction.intro")}</p>

          {error && <p className="form-error" role="alert">{error}</p>}
          {blocked && (
            <p className="form-error" role="alert" data-testid="shell-loader-blocked">
              <strong>{t("shellSetup.loaderAction.blocked")}:</strong> {blocked}
            </p>
          )}

          <dl className="shell-loader-impact">
            <dt>{t("shellSetup.loaderAction.action")}</dt>
            <dd>{loaderActionLabel(plan.action, language)}</dd>
            <dt>{t("shellSetup.loaderAction.target")}</dt>
            <dd>
              <code>{plan.target ?? t("shellSetup.loaderAction.noTarget")}</code>
            </dd>
            <dt>{t("shellSetup.loaderAction.current")}</dt>
            <dd>{loaderBlockStateLabel(plan.current, language)}</dd>
            <dt>{t("shellSetup.loaderAction.blockChange")}</dt>
            <dd>{loaderBlockChangeLabel(plan.blockChange, language)}</dd>
            <dt>{t("shellSetup.loaderAction.enabledIntent")}</dt>
            <dd>{loaderEnabledIntentLabel(plan, language)}</dd>
            <dt>{t("shellSetup.loaderAction.backup")}</dt>
            <dd>{loaderBackupNotice(plan, language)}</dd>
          </dl>

          {shared && (
            <p className="hint warning" data-testid="shell-loader-shared">{shared}</p>
          )}

          {(showCurrentBlock || showInstallBlock) && (
            <details className="shell-loader-code">
              <summary>{t("shellSetup.showShellCode")}</summary>
              {showCurrentBlock && (
                <div>
                  <p><strong>{t("shellSetup.loaderAction.currentBlock")}:</strong></p>
                  <pre className="code-block">{plan.currentBlock}</pre>
                </div>
              )}
              {showInstallBlock && (
                <div>
                  <p><strong>{t("shellSetup.loaderAction.block")}:</strong></p>
                  <pre className="code-block">{plan.block}</pre>
                </div>
              )}
            </details>
          )}

          <p className="hint">{t("shellSetup.loaderAction.dataUntouched")}</p>
          <p className="hint">{t("shellSetup.loaderAction.dialogKeys")}</p>
        </div>

        <ModalFooter>
          <button ref={cancelRef} type="button" className="btn-secondary" onClick={onCancel} disabled={busy}>
            {t("common.cancel")}
          </button>
          <button
            type="button"
            className="btn-primary"
            onClick={onConfirm}
            disabled={busy || Boolean(plan.blocked)}
          >
            {busy ? t("shellSetup.loaderAction.confirming") : t("shellSetup.loaderAction.confirm")}
          </button>
        </ModalFooter>
      </div>
    </Modal>
  );
}

export default ShellLoaderDialog;
