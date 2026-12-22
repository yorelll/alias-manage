import { useEffect } from "react";
import type { MutableRefObject } from "react";
import { focusIsLost, shouldRestoreBusyFocus } from "./lib";

/** Focus bookkeeping recorded by the control that starts an async action. */
export interface BusyFocusRequest {
  /** Control that held focus when the action started (null for unfocused clicks). */
  target: HTMLElement | null;
  /** Target used when the trigger unmounted or stayed disabled. */
  fallback?: () => HTMLElement | null;
}

function isUnavailable(element: HTMLElement): boolean {
  return Boolean((element as HTMLButtonElement).disabled)
    || element.hasAttribute("disabled")
    || element.getAttribute("aria-disabled") === "true";
}

/**
 * Return focus to the control that started an async action once it finishes,
 * but only when focus was genuinely lost to <body> and the control is usable
 * again. If the trigger unmounted or stayed disabled, focus the action's
 * fallback instead; focus moved by the user (including error summaries) is
 * never stolen.
 */
export function useBusyFocus(
  busy: boolean,
  pendingRef: MutableRefObject<BusyFocusRequest | null>,
): void {
  useEffect(() => {
    if (busy) return;
    const pending = pendingRef.current;
    if (!pending) return;
    pendingRef.current = null;
    const lost = focusIsLost(document.activeElement, document.body);
    const target = pending.target;
    if (target && shouldRestoreBusyFocus({
      stillBusy: false,
      connected: target.isConnected,
      disabled: isUnavailable(target),
      activeIsLost: lost,
    })) {
      target.focus();
      return;
    }
    if (!lost) return;
    const fallback = pending.fallback?.();
    if (fallback?.isConnected && !isUnavailable(fallback)) fallback.focus();
  }, [busy]);
}
