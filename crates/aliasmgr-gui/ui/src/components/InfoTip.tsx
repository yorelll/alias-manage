import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { isImeComposing } from "../lib";
import { Icon } from "./Icon";

/** Compact ⓘ help button with a click/hover popover for explanations. */
export function InfoTip({ label, children, text, testId }: { label: string; children?: ReactNode; text?: string; testId?: string }) {
  const [open, setOpen] = useState(false);
  const openRef = useRef(open);
  openRef.current = open;
  const rootRef = useRef<HTMLSpanElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const popoverId = useId();

  // Escape closes only the help popover, wherever focus currently is. The
  // listener is registered on mount (child effects run before the parent
  // Modal's effect) and in the capture phase, so it wins over the modal's
  // bubble-phase Escape handler even if a tooltip was rendered later.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!openRef.current) return;
      if (event.defaultPrevented || isImeComposing(event)) return;
      if (event.key !== "Escape") return;
      // Only a visible, active-layer tooltip may claim Escape. Hidden sections,
      // background branches made inert by a modal, and tooltips outside an open
      // modal must let the modal/other Escape handler receive the event.
      const root = rootRef.current;
      if (!root || root.closest("[inert], [hidden]")) return;
      const activeModal = document.querySelector(
        '[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]',
      );
      if (activeModal && !activeModal.contains(root)) return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      buttonRef.current?.focus();
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => document.removeEventListener("keydown", onKeyDown, true);
  }, []);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
    };
  }, [open]);

  return (
    <span className="info-tip" ref={rootRef} data-testid={testId}>
      <button
        ref={buttonRef}
        type="button"
        className="icon-button info-tip-button"
        aria-label={label}
        aria-expanded={open}
        aria-controls={open ? popoverId : undefined}
        title={label}
        onClick={() => setOpen((value) => !value)}
      >
        <Icon name="info" size={14} />
      </button>
      {open && (
        <span className="info-popover" id={popoverId} role="dialog" aria-label={label}>
          {children ?? text}
        </span>
      )}
    </span>
  );
}

export default InfoTip;
