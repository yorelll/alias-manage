import { Fragment, useEffect, useRef, useState } from "react";
import type { AliasDto } from "../lib";
import { pathModeLabel, pathOriginLabel, restrictionModeLabel, shellLabel, targetTypeLabel } from "../lib";
import { useI18n } from "../language";

interface AliasTableProps {
  aliases: AliasDto[];
  onEdit?: (alias: AliasDto) => void;
  onToggle?: (alias: AliasDto) => void;
  onDelete?: (alias: AliasDto) => void;
  onCancelDelete?: () => void;
  pendingDeleteId?: string | null;
  confirmDeleteDisabled?: boolean;
}

function environmentEntries(alias: AliasDto): Array<[string, string]> {
  return Object.entries(alias.environment ?? {});
}

export function AliasTable({ aliases, onEdit, onToggle, onDelete, onCancelDelete, pendingDeleteId, confirmDeleteDisabled }: AliasTableProps) {
  const { language, t } = useI18n();
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const pendingConfirmRef = useRef<HTMLButtonElement | null>(null);
  const deleteButtons = useRef(new Map<string, HTMLButtonElement>());
  const returnFocusId = useRef<string | null>(null);

  // Entering the confirm state moves keyboard focus onto the confirm button
  // (kept focusable with aria-disabled while the arm delay runs).
  useEffect(() => {
    if (!pendingDeleteId) return;
    pendingConfirmRef.current?.focus();
  }, [pendingDeleteId]);

  // Escape cancels a pending delete; focus returns to that row's Delete button.
  useEffect(() => {
    if (!pendingDeleteId || !onCancelDelete) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        returnFocusId.current = pendingDeleteId;
        onCancelDelete();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [pendingDeleteId, onCancelDelete]);

  // Leaving the confirm state (Cancel or Escape) restores focus to the row.
  useEffect(() => {
    if (pendingDeleteId) return;
    const id = returnFocusId.current;
    returnFocusId.current = null;
    if (!id) return;
    const target = deleteButtons.current.get(id);
    if (target?.isConnected) target.focus();
  }, [pendingDeleteId]);

  const shellsText = (alias: AliasDto) => alias.shells.map((shell) => shellLabel(shell, language)).join(", ") || "—";

  return (
    <div className="table-scroll">
      <table className="alias-table">
        <thead>
          <tr>
            <th scope="col"><span className="visually-hidden">{t("table.detailsHidden")}</span></th>
            <th scope="col">{t("table.name")}</th>
            <th scope="col">{t("table.target")}</th>
            <th scope="col">{t("table.targetType")}</th>
            <th scope="col">{t("table.shells")}</th>
            <th scope="col">{t("table.description")}</th>
            <th scope="col">{t("table.tags")}</th>
            <th scope="col">{t("table.status")}</th>
            <th scope="col">{t("table.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {aliases.map((alias) => {
            const pending = pendingDeleteId === alias.id;
            const expanded = expandedId === alias.id;
            const detailsId = `alias-details-${alias.id}`;
            const env = environmentEntries(alias);
            return (
              <Fragment key={alias.id}>
                <tr className={pending ? "alias-row-pending-delete" : undefined}>
                  <td>
                    <button
                      type="button"
                      className="btn-details"
                      aria-expanded={expanded}
                      aria-controls={detailsId}
                      aria-label={t(expanded ? "table.hideDetails" : "table.showDetails", { name: alias.name })}
                      onClick={() => setExpandedId(expanded ? null : alias.id)}
                    >
                      {expanded ? t("table.hide") : t("table.details")}
                    </button>
                  </td>
                  <td className="cell-name">{alias.name}</td>
                  <td className="cell-target">{alias.executable}</td>
                  <td className="cell-target-type">{targetTypeLabel(alias.target_type, language)}</td>
                  <td className="cell-shells">{shellsText(alias)}</td>
                  <td className="cell-description" title={alias.description}>{alias.description || "—"}</td>
                  <td className="cell-tags">{alias.tags.length > 0
                    ? <span className="tag-chip-list">{alias.tags.map((tag) => <span className="tag-chip" key={tag}>{tag}</span>)}</span>
                    : "—"}</td>
                  <td><span className={`status-text ${alias.enabled ? "is-enabled" : "is-disabled"}`}>{t(alias.enabled ? "table.enabled" : "table.disabled")}</span></td>
                  <td className="alias-actions">
                    {onToggle && (
                      <button type="button" onClick={() => onToggle(alias)} aria-label={t(alias.enabled ? "table.disableAria" : "table.enableAria", { name: alias.name })}>
                        {t(alias.enabled ? "table.disable" : "table.enable")}
                      </button>
                    )}
                    {onEdit && <button type="button" onClick={() => onEdit(alias)} aria-label={t("table.editAria", { name: alias.name })}>{t("table.edit")}</button>}
                    {onDelete && (pending ? (
                      <>
                        <button
                          ref={(node) => { if (node && pending) pendingConfirmRef.current = node; }}
                          type="button"
                          className="btn-danger"
                          aria-disabled={confirmDeleteDisabled}
                          aria-describedby={confirmDeleteDisabled ? `delete-arming-${alias.id}` : undefined}
                          onClick={() => { if (!confirmDeleteDisabled) onDelete(alias); }}
                        >
                          {confirmDeleteDisabled ? t("table.deleteArming") : t("table.confirmDelete")}
                        </button>
                        {onCancelDelete && (
                          <button
                            type="button"
                            onClick={() => {
                              returnFocusId.current = alias.id;
                              onCancelDelete();
                            }}
                          >
                            {t("common.cancel")}
                          </button>
                        )}
                        {confirmDeleteDisabled && (
                          <span id={`delete-arming-${alias.id}`} className="visually-hidden" role="status">
                            {t("table.deleteArmingStatus")}
                          </span>
                        )}
                      </>
                    ) : (
                      <button
                        ref={(node) => {
                          if (node) deleteButtons.current.set(alias.id, node);
                          else deleteButtons.current.delete(alias.id);
                        }}
                        type="button"
                        className="btn-danger"
                        onClick={() => onDelete(alias)}
                        aria-label={t("table.deleteAria", { name: alias.name })}
                      >
                        {t("table.delete")}
                      </button>
                    ))}
                  </td>
                </tr>
                {expanded && (
                  <tr key={`${alias.id}-details`} id={detailsId} className="alias-details-row">
                    <td colSpan={9}>
                      <dl className="detail-grid">
                        <dt>{t("detail.targetType")}</dt><dd>{targetTypeLabel(alias.target_type, language)}</dd>
                        <dt>{t("detail.shells")}</dt><dd>{shellsText(alias)}</dd>
                        <dt>{t("detail.passArgs")}</dt><dd>{t(alias.pass_args ? "common.yes" : "common.no")}</dd>
                        <dt>{t("detail.fixedArgs")}</dt>
                        <dd>{alias.fixed_args.length > 0
                          ? <ol className="detail-args">{alias.fixed_args.map((argument, index) => <li key={index}><code>{argument}</code></li>)}</ol>
                          : "—"}</dd>
                        <dt>{t("detail.workingDirectory")}</dt><dd>{alias.working_directory ?? "—"}</dd>
                        <dt>{t("detail.environment")}</dt>
                        <dd>{env.length > 0
                          ? <ul className="detail-env">{env.map(([key, value]) => <li key={key}><code>{key}</code> = <code>{value}</code></li>)}</ul>
                          : "—"}</dd>
                        <dt>{t("detail.pathMode")}</dt><dd>{pathModeLabel(alias.path_mode, language)}</dd>
                        <dt>{t("detail.pathOrigin")}</dt><dd>{pathOriginLabel(alias.path_origin, language)}</dd>
                        <dt>{t("detail.restriction")}</dt>
                        <dd>{alias.restriction
                          ? (
                            <>
                              <span className="restriction-badge">
                                {t("restriction.badge", { mode: restrictionModeLabel(alias.restriction.mode, language) })}
                              </span>
                              {alias.restriction.paths.length > 0 && (
                                <span className="restriction-paths">{alias.restriction.paths.join(", ")}</span>
                              )}
                            </>
                          )
                          : "—"}</dd>
                        <dt>{t("detail.revision")}</dt><dd>{alias.revision}</dd>
                        <dt>{t("detail.id")}</dt><dd className="mono">{alias.id}</dd>
                      </dl>
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
