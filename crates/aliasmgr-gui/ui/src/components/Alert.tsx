import type { ReactNode } from "react";
import { Icon } from "./Icon";

export type AlertTone = "info" | "success" | "warning" | "danger";

const ALERT_ICONS = {
  info: "info",
  success: "circle-check",
  warning: "alert-triangle",
  danger: "circle-x",
} as const;

interface AlertProps {
  tone?: AlertTone;
  title?: ReactNode;
  children?: ReactNode;
  action?: ReactNode;
  onDismiss?: () => void;
  dismissLabel?: string;
  role?: "status" | "alert";
  testId?: string;
  className?: string;
}

/** Inline callout with an icon, optional title, one action and a dismiss button. */
export function Alert({
  tone = "info",
  title,
  children,
  action,
  onDismiss,
  dismissLabel,
  role,
  testId,
  className,
}: AlertProps) {
  return (
    <div
      className={`alert alert-${tone}${className ? ` ${className}` : ""}`}
      role={role ?? (tone === "danger" || tone === "warning" ? "alert" : "status")}
      data-testid={testId}
    >
      <Icon name={ALERT_ICONS[tone]} size={18} className="alert-icon" />
      <div className="alert-body">
        {title && <p className="alert-title">{title}</p>}
        {children && <div className="alert-content">{children}</div>}
      </div>
      {action && <div className="alert-action">{action}</div>}
      {onDismiss && (
        <button
          type="button"
          className="icon-button alert-dismiss"
          aria-label={dismissLabel}
          onClick={onDismiss}
        >
          <Icon name="x" size={14} />
        </button>
      )}
    </div>
  );
}

export default Alert;
