import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { LocalizedMessage } from "../lib";
import { useI18n } from "../language";
import { Icon } from "./Icon";

export type ToastTone = "success" | "info" | "warning" | "danger";

export interface ToastInput {
  id?: string;
  tone?: ToastTone;
  message: LocalizedMessage | string;
  /** Auto-dismiss delay; errors stay until dismissed. */
  durationMs?: number;
  action?: { label: string; onClick: () => void };
}

interface ToastRecord {
  id: string;
  tone: ToastTone;
  message: LocalizedMessage | string;
  action?: { label: string; onClick: () => void };
}

interface ToastContextValue {
  push: (toast: ToastInput) => void;
  dismiss: (id: string) => void;
}

const ToastContext = createContext<ToastContextValue>({ push: () => undefined, dismiss: () => undefined });

export function useToast(): ToastContextValue {
  return useContext(ToastContext);
}

const TOAST_DURATION_MS = 4500;
let toastSequence = 0;

const TOAST_ICONS = {
  success: "circle-check",
  info: "info",
  warning: "alert-triangle",
  danger: "circle-x",
} as const;

/** App-wide lightweight toast region; success/info auto-dismiss, errors stay. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const { language, t } = useI18n();
  const [toasts, setToasts] = useState<ToastRecord[]>([]);
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());

  const dismiss = useCallback((id: string) => {
    const timer = timers.current.get(id);
    if (timer) {
      clearTimeout(timer);
      timers.current.delete(id);
    }
    setToasts((current) => current.filter((toast) => toast.id !== id));
  }, []);

  const push = useCallback((input: ToastInput) => {
    const id = input.id ?? `toast-${++toastSequence}`;
    const tone = input.tone ?? "success";
    const record: ToastRecord = { id, tone, message: input.message, action: input.action };
    // Single toast slot: a newer notification replaces older ones (and cancels
    // their timers) so consecutive actions never stack toasts over the UI.
    for (const timer of timers.current.values()) clearTimeout(timer);
    timers.current.clear();
    setToasts([record]);
    if (tone !== "danger") {
      timers.current.set(id, setTimeout(() => {
        timers.current.delete(id);
        setToasts((current) => current.filter((toast) => toast.id !== id));
      }, input.durationMs ?? TOAST_DURATION_MS));
    }
  }, []);

  useEffect(() => () => {
    for (const timer of timers.current.values()) clearTimeout(timer);
    timers.current.clear();
  }, []);

  const value = useMemo<ToastContextValue>(() => ({ push, dismiss }), [push, dismiss]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="toast-region" data-toast-layer="true" role="region" aria-label={t("toast.region")} aria-live="polite">
        {toasts.map((toast) => (
          <div
            key={toast.id}
            className={`toast toast-${toast.tone}`}
            role={toast.tone === "danger" ? "alert" : "status"}
            data-testid="toast"
          >
            <Icon name={TOAST_ICONS[toast.tone]} size={16} className="toast-icon" />
            <span className="toast-message">
              {typeof toast.message === "string" ? toast.message : toast.message.render(language, t)}
            </span>
            {toast.action && (
              <button
                type="button"
                className="btn-ghost btn-sm toast-action"
                onClick={() => { toast.action?.onClick(); dismiss(toast.id); }}
              >
                {toast.action.label}
              </button>
            )}
            <button
              type="button"
              className="icon-button toast-dismiss"
              aria-label={t("toast.dismiss")}
              onClick={() => dismiss(toast.id)}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export default ToastProvider;
