import { useEffect, useRef } from "react";
import type { LoaderActionPlan } from "../lib";
import {
  isImeComposing,
  loaderActionLabel,
  loaderBackupNotice,
  loaderBlockChangeLabel,
  loaderBlockedText,
  loaderBlockStateLabel,
  loaderEnabledIntentLabel,
  loaderSharedCaveat,
  resolveFocusTrapIndex,
  shellLabel,
} from "../lib";
import { useI18n } from "../language";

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
 * Mark every sibling branch around the dialog inert so background controls
 * are unreachable by keyboard, pointer and assistive technology while open.
 */
function isolateBackground(backdrop: HTMLElement): () => void {
  const restored: Array<{ node: Element; inert: boolean; ariaHidden: string | null }> = [];
  let node: Element = backdrop;
  while (node.parentElement && node.parentElement !== document.documentElement) {
    const parent = node.parentElement;
    for (const sibling of Array.from(parent.children)) {
      if (sibling === node || sibling.tagName === "SCRIPT" || sibling.tagName === "STYLE") continue;
      restored.push({
        node: sibling,
        inert: sibling.hasAttribute("inert"),
        ariaHidden: sibling.getAttribute("aria-hidden"),
      });
      if (!sibling.hasAttribute("inert")) sibling.setAttribute("inert", "");
      if (sibling.getAttribute("aria-hidden") !== "true") sibling.setAttribute("aria-hidden", "true");
    }
    node = parent;
  }
  return () => {
    for (const entry of restored) {
      if (!entry.inert) entry.node.removeAttribute("inert");
      if (entry.ariaHidden === null) entry.node.removeAttribute("aria-hidden");
      else entry.node.setAttribute("aria-hidden", entry.ariaHidden);
    }
  };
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
  opener: openerProp,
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
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const backdropRef = useRef<HTMLDivElement | null>(null);
  const busyRef = useRef(busy);
  const onCancelRef = useRef(onCancel);
  busyRef.current = busy;
  onCancelRef.current = onCancel;

  // Record the opener, keep the background inert, trap Tab/Shift+Tab inside
  // the dialog, close on Escape unless an action is running, and hand focus
  // back to the trigger after the background is restored.
  useEffect(() => {
    const active = document.activeElement;
    const opener = openerProp && openerProp.isConnected
      ? openerProp
      : active instanceof HTMLElement && active !== document.body ? active : null;
    const restoreBackground = backdropRef.current ? isolateBackground(backdropRef.current) : () => undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (isImeComposing(event)) return;
      if (event.key === "Escape") {
        if (busyRef.current) return;
        event.preventDefault();
        onCancelRef.current();
        return;
      }
      if (event.key !== "Tab") return;
      const dialog = dialogRef.current;
      if (!dialog) return;
      const focusable = Array.from(dialog.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
      )).filter((element) => element.getClientRects().length > 0);
      if (focusable.length === 0) {
        event.preventDefault();
        dialog.focus();
        return;
      }
      const currentIndex = focusable.indexOf(document.activeElement as HTMLElement);
      const targetIndex = resolveFocusTrapIndex({ currentIndex, count: focusable.length, shiftKey: event.shiftKey });
      if (targetIndex === null) return;
      event.preventDefault();
      focusable[targetIndex]?.focus();
    };
    document.addEventListener("keydown", onKeyDown);
    cancelRef.current?.focus();
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      // Restore the background first: the trigger sits inside an inert
      // subtree, so focusing it before cleanup would be rejected.
      restoreBackground();
      if (opener?.isConnected && opener !== document.body && !opener.hasAttribute("disabled")) opener.focus();
    };
  }, [openerProp]);

  // While busy both actions are disabled; keep focus on the dialog container
  // so Escape/Tab handling never falls back to the document body.
  useEffect(() => {
    if (busy) dialogRef.current?.focus();
  }, [busy]);

  return (
    <div className="shell-loader-backdrop" data-testid="shell-loader-backdrop" ref={backdropRef}>
      <div
        ref={dialogRef}
        className="shell-loader-dialog"
        role="dialog"
        aria-modal="true"
        aria-busy={busy || undefined}
        aria-labelledby="shell-loader-dialog-title"
        tabIndex={-1}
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
          <button ref={cancelRef} type="button" onClick={onCancel} disabled={busy}>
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
