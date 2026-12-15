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

interface ShellLoaderDialogProps {
  plan: LoaderActionPlan;
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
  onCancel: () => void;
}

/**
 * Impact preview and explicit confirmation for a per-shell loader action.
 * Everything shown comes from the shared core plan; nothing is written until
 * the user presses Confirm, and Cancel leaves the profile and config intact.
 */
export function ShellLoaderDialog({
  plan,
  busy,
  error,
  onConfirm,
  onCancel,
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

  return (
    <div className="shell-loader-backdrop" data-testid="shell-loader-backdrop">
      <div
        className="shell-loader-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="shell-loader-dialog-title"
        data-testid="shell-loader-dialog"
        data-action={plan.action}
        data-shell={plan.shell}
      >
        <h3 id="shell-loader-dialog-title">{t(titleKey)} — {label}</h3>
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

        <p className="hint">{t("shellSetup.loaderAction.dataUntouched")}</p>
        <p className="hint">{t("shellSetup.loaderAction.dialogKeys")}</p>

        <div className="form-actions">
          <button type="button" onClick={onCancel} disabled={busy}>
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
        </div>
      </div>
    </div>
  );
}

export default ShellLoaderDialog;
