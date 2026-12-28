import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { isImeComposing } from "../lib";
import { Icon } from "./Icon";

/** Compact ⓘ help button with a click/hover popover for explanations. */
export function InfoTip({ label, children, text, testId }: { label: string; children?: ReactNode; text?: string; testId?: string }) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLSpanElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const popoverId = useId();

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
    <span
      className="info-tip"
      ref={rootRef}
      data-testid={testId}
      onKeyDown={(event) => {
        // Handle Escape inside the React tree (before the document-level modal
        // listener) so closing a help popover never closes or discards the
        // surrounding dialog.
        if (event.key !== "Escape" || isImeComposing(event)) return;
        event.preventDefault();
        event.stopPropagation();
        if (open) {
          setOpen(false);
          buttonRef.current?.focus();
        }
      }}
    >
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
