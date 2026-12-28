import { useEffect, useRef } from "react";
import type { ReactNode } from "react";
import { Icon } from "./Icon";
import { Modal, ModalFooter } from "./Modal";

interface ConfirmDialogProps {
  title: string;
  description: string;
  confirmLabel: string;
  busyLabel?: string;
  cancelLabel: string;
  busy?: boolean;
  /** Inline failure from the last confirmation attempt, rendered inside the dialog body. */
  error?: ReactNode;
  danger?: boolean;
  icon?: "trash" | "alert-triangle";
  onConfirm: () => void;
  onCancel: () => void;
  testId?: string;
}

/**
 * AlertDialog for destructive confirmations. Focus starts on the safe Cancel
 * action, Escape and overlay click cancel (unless busy), and the confirm
 * action uses the solid danger treatment. Action failures stay inside the
 * dialog (the background is inert while it is open).
 */
export function ConfirmDialog({
  title,
  description,
  confirmLabel,
  busyLabel,
  cancelLabel,
  busy = false,
  error,
  danger = true,
  icon = "trash",
  onConfirm,
  onCancel,
  testId = "confirm-dialog",
}: ConfirmDialogProps) {
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const errorRef = useRef<HTMLParagraphElement | null>(null);
  const titleId = `${testId}-title`;
  const descId = `${testId}-desc`;

  // A failed confirmation keeps the dialog open: move focus to the inline
  // error so keyboard and screen-reader users hear why nothing happened.
  useEffect(() => {
    if (error) errorRef.current?.focus({ preventScroll: true });
  }, [error]);

  return (
    <Modal
      role="alertdialog"
      size="sm"
      labelledBy={titleId}
      describedBy={descId}
      busy={busy}
      initialFocusRef={cancelRef}
      onRequestClose={onCancel}
      testId={testId}
      className="confirm-dialog"
    >
      <div className="modal-body confirm-dialog-body">
        <div className="confirm-dialog-row">
          <span className={`confirm-dialog-icon${danger ? " is-danger" : ""}`} aria-hidden="true">
            <Icon name={icon} size={20} />
          </span>
          <div>
            <h2 id={titleId} className="modal-title">{title}</h2>
            <p id={descId} className="modal-description">{description}</p>
          </div>
        </div>
        {error && (
          <p
            ref={errorRef}
            className="form-error confirm-dialog-error"
            role="alert"
            tabIndex={-1}
            data-testid="confirm-dialog-error"
          >
            {error}
          </p>
        )}
      </div>
      <ModalFooter>
        <button type="button" className="btn-secondary" ref={cancelRef} onClick={onCancel} disabled={busy}>
          {cancelLabel}
        </button>
        <button
          type="button"
          className={danger ? "btn-danger btn-danger-solid" : "btn-primary"}
          onClick={onConfirm}
          disabled={busy}
          aria-busy={busy || undefined}
        >
          {busy ? (busyLabel ?? confirmLabel) : confirmLabel}
        </button>
      </ModalFooter>
    </Modal>
  );
}

export default ConfirmDialog;
