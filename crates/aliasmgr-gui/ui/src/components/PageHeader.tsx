import type { ReactNode, RefObject } from "react";

interface PageHeaderProps {
  title: string;
  subtitle?: ReactNode;
  titleId?: string;
  titleRef?: RefObject<HTMLHeadingElement>;
  actions?: ReactNode;
  /** Extra meta shown next to the title (status badge etc.). */
  meta?: ReactNode;
}

/** Unified page header: h1 22/600 + one-line subtitle/status + at most one primary CTA. */
export function PageHeader({ title, subtitle, titleId, titleRef, actions, meta }: PageHeaderProps) {
  return (
    <header className="page-header">
      <div className="page-heading">
        <div className="page-heading-row">
          <h1 id={titleId} className="page-title" tabIndex={-1} ref={titleRef}>{title}</h1>
          {meta}
        </div>
        {subtitle && <p className="page-subtitle">{subtitle}</p>}
      </div>
      {actions && <div className="page-actions">{actions}</div>}
    </header>
  );
}

export default PageHeader;
