import type { ReactNode } from "react";
import type { IconName } from "./Icon";
import { Icon } from "./Icon";

interface EmptyStateProps {
  icon?: IconName;
  title: string;
  description?: string;
  action?: ReactNode;
  tone?: "neutral" | "success" | "danger";
  testId?: string;
}

/** Unified empty / success-hero state: icon, short title, one line, optional action. */
export function EmptyState({ icon = "circle", title, description, action, tone = "neutral", testId }: EmptyStateProps) {
  return (
    <div className={`empty-state empty-state-${tone}`} data-testid={testId}>
      <span className="empty-state-icon" aria-hidden="true">
        <Icon name={icon} size={24} />
      </span>
      <p className="empty-state-title">{title}</p>
      {description && <p className="empty-state-description">{description}</p>}
      {action && <div className="empty-state-action">{action}</div>}
    </div>
  );
}

export default EmptyState;
