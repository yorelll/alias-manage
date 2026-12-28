import { useEffect, useRef } from "react";
import type { MouseEvent, ReactNode, RefObject } from "react";
import { isImeComposing, resolveFocusTrapIndex } from "../lib";
import { Icon } from "./Icon";

export type ModalRole = "dialog" | "alertdialog";

interface ModalProps {
  children: ReactNode;
  /** id of the heading that names the dialog. */
  labelledBy: string;
  /** id of the short description shown under the heading. */
  describedBy?: string;
  role?: ModalRole;
  /** Centered dialog (default) or a right-hand sheet. */
  variant?: "center" | "sheet";
  size?: "sm" | "md" | "lg";
  busy?: boolean;
  /** Control that should receive focus when the modal opens. */
  initialFocusRef?: RefObject<HTMLElement | null>;
  /** Called on Escape or an overlay click; ignored while busy. */
  onRequestClose?: () => void;
  /** Control that opened the dialog; focus returns here when it closes. */
  opener?: HTMLElement | null;
  testId?: string;
  className?: string;
}

/**
 * Elements that participate in the modal Tab order. Native tabbable controls
 * that explicitly opt out with tabindex="-1" (hidden file inputs, programmatic
 * heading targets) are excluded, and <summary> is included so disclosure
 * toggles inside dialogs stay reachable instead of dropping the trap to the
 * first or last control.
 */
export const MODAL_FOCUSABLE_SELECTOR = [
  'button:not([disabled]):not([tabindex="-1"])',
  'a[href]:not([tabindex="-1"])',
  'input:not([disabled]):not([tabindex="-1"])',
  'select:not([disabled]):not([tabindex="-1"])',
  'textarea:not([disabled]):not([tabindex="-1"])',
  'summary:not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

/**
 * Mark every sibling branch around the dialog inert so background controls
 * are unreachable by keyboard, pointer and assistive technology while open.
 */
export function isolateBackground(backdrop: HTMLElement): () => void {
  const restored: Array<{ node: Element; inert: boolean; ariaHidden: string | null }> = [];
  let node: Element = backdrop;
  while (node.parentElement && node.parentElement !== document.documentElement) {
    const parent = node.parentElement;
    for (const sibling of Array.from(parent.children)) {
      if (sibling === node || sibling.tagName === "SCRIPT" || sibling.tagName === "STYLE") continue;
      // Toasts sit above modals by design and must stay live (not inert/aria-hidden)
      // so announcements from inside a dialog still reach assistive technology.
      if (sibling.classList.contains("toast-region") || sibling.hasAttribute("data-toast-layer")) continue;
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

function visibleFocusable(dialog: HTMLElement): HTMLElement[] {
  return Array.from(dialog.querySelectorAll<HTMLElement>(MODAL_FOCUSABLE_SELECTOR))
    .filter((element) => element.getClientRects().length > 0);
}

/**
 * Shared modal primitive: centred dialog or side sheet with backdrop, inert
 * background, initial focus, Tab/Shift+Tab trap, Escape/overlay dismissal
 * gated by busy, scroll lock and focus return to the opener.
 */
export function Modal({
  children,
  labelledBy,
  describedBy,
  role = "dialog",
  variant = "center",
  size = "md",
  busy = false,
  initialFocusRef,
  onRequestClose,
  opener: openerProp,
  testId,
  className,
}: ModalProps) {
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const backdropRef = useRef<HTMLDivElement | null>(null);
  const busyRef = useRef(busy);
  const onRequestCloseRef = useRef(onRequestClose);
  busyRef.current = busy;
  onRequestCloseRef.current = onRequestClose;

  // Record the opener, isolate the background, trap Tab, close on Escape and
  // hand focus back to the trigger once the background is restored.
  useEffect(() => {
    const active = document.activeElement;
    const opener = openerProp && openerProp.isConnected
      ? openerProp
      : active instanceof HTMLElement && active !== document.body ? active : null;
    const restoreBackground = backdropRef.current ? isolateBackground(backdropRef.current) : () => undefined;
    const scroller = document.querySelector<HTMLElement>(".main-scroll");
    const previousOverflow = scroller?.style.overflowY ?? "";
    if (scroller) scroller.style.overflowY = "hidden";
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (isImeComposing(event)) return;
      if (event.key === "Escape") {
        if (busyRef.current) return;
        event.preventDefault();
        onRequestCloseRef.current?.();
        return;
      }
      if (event.key !== "Tab") return;
      const dialog = dialogRef.current;
      if (!dialog) return;
      const focusable = visibleFocusable(dialog);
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
    const initial = initialFocusRef?.current;
    if (initial && !(initial as HTMLButtonElement).disabled) {
      initial.focus();
    } else {
      const dialog = dialogRef.current;
      const focusable = dialog ? visibleFocusable(dialog) : [];
      (focusable[0] ?? dialog)?.focus();
    }
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      // Restore the background first: the trigger sits inside an inert
      // subtree, so focusing it before cleanup would be rejected.
      restoreBackground();
      if (scroller) scroller.style.overflowY = previousOverflow;
      if (opener?.isConnected && opener !== document.body && !opener.hasAttribute("disabled")) opener.focus();
    };
  }, [openerProp, initialFocusRef]);

  // While busy both actions may be disabled; keep focus on the dialog so
  // Escape/Tab handling never falls back to the document body.
  useEffect(() => {
    if (busy) dialogRef.current?.focus();
  }, [busy]);

  const onBackdropMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    if (busyRef.current) return;
    if (event.target === backdropRef.current) onRequestCloseRef.current?.();
  };

  return (
    <div
      className={`modal-backdrop modal-backdrop-${variant}`}
      data-testid={testId ? `${testId}-backdrop` : undefined}
      ref={backdropRef}
      onMouseDown={onBackdropMouseDown}
    >
      <div
        ref={dialogRef}
        className={`modal modal-${variant} modal-${size}${className ? ` ${className}` : ""}`}
        role={role}
        aria-modal="true"
        aria-busy={busy || undefined}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={-1}
        data-testid={testId}
      >
        {children}
      </div>
    </div>
  );
}

export function ModalHeader({
  id,
  title,
  description,
  descriptionId,
  closeLabel,
  onClose,
  busy = false,
}: {
  id: string;
  title: string;
  description?: string;
  descriptionId?: string;
  closeLabel: string;
  onClose?: () => void;
  busy?: boolean;
}) {
  return (
    <header className="modal-header">
      <div className="modal-heading">
        <h2 id={id} className="modal-title" tabIndex={-1}>{title}</h2>
        {description && <p id={descriptionId} className="modal-description">{description}</p>}
      </div>
      {onClose && (
        <button
          type="button"
          className="icon-button modal-close"
          aria-label={closeLabel}
          onClick={onClose}
          disabled={busy}
        >
          <Icon name="x" size={16} />
        </button>
      )}
    </header>
  );
}

export function ModalFooter({ children }: { children: ReactNode }) {
  return <footer className="modal-footer">{children}</footer>;
}

export default Modal;
