import type { ReactNode } from "react";
import type { IconName } from "./Icon";
import { Icon } from "./Icon";

export type BadgeTone = "neutral" | "success" | "warning" | "danger" | "info" | "accent";

interface BadgeProps {
  tone?: BadgeTone;
  icon?: IconName;
  dot?: boolean;
  children: ReactNode;
  className?: string;
  title?: string;
}

/** Compact status badge with an optional icon/dot so colour is never the only cue. */
export function Badge({ tone = "neutral", icon, dot = false, children, className, title }: BadgeProps) {
  return (
    <span className={`badge badge-${tone}${className ? ` ${className}` : ""}`} title={title}>
      {dot && <span className="status-dot" aria-hidden="true" />}
      {icon && <Icon name={icon} size={12} />}
      <span className="badge-text">{children}</span>
    </span>
  );
}

/** Small semantic status dot; always pair with visible text or an aria-label. */
export function StatusDot({ tone = "neutral", label }: { tone?: BadgeTone; label?: string }) {
  return <span className={`status-dot status-dot-${tone}`} aria-hidden={label ? undefined : true} aria-label={label} />;
}

export default Badge;
