import { Fragment, useEffect, useRef, useState } from "react";
import type { AliasDto, AliasRowAction } from "../lib";
import {
  environmentDisplayValue,
  isImeComposing,
  nextDeleteFocusTarget,
  pathModeLabel,
  pathOriginLabel,
  restrictionModeLabel,
  shellLabel,
  shouldCancelDeleteConfirm,
  shouldRestoreRowFocus,
  targetTypeLabel,
} from "../lib";
import { useI18n } from "../language";

interface AliasTableProps {
  aliases: AliasDto[];
  onEdit?: (alias: AliasDto) => void;
  onToggle?: (alias: AliasDto) => void;
  onDelete?: (alias: AliasDto) => void;
  onCancelDelete?: () => void;
  pendingDeleteId?: string | null;
  confirmDeleteDisabled?: boolean;
  /** Id of the alias most recently deleted; used to place focus after removal. */
  deletedAliasId?: string | null;
  /** Focus fallback when the deleted row leaves no sibling to land on. */
  onDeleteFocusFallback?: () => void;
  /** Row actions currently in flight, keyed by alias id. */
  busyAliases?: Record<string, AliasRowAction>;
  /** True while a filter/search request is in flight and old rows stay visible. */
  searching?: boolean;
}

function environmentEntries(alias: AliasDto): Array<[string, string]> {
  return Object.entries(alias.environment ?? {});
}

export function AliasTable({
  aliases,
  onEdit,
  onToggle,
  onDelete,
  onCancelDelete,
  pendingDeleteId,
  confirmDeleteDisabled,
  deletedAliasId,
  onDeleteFocusFallback,
  busyAliases = {},
  searching = false,
}: AliasTableProps) {
  const { language, t } = useI18n();
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const pendingConfirmRef = useRef<HTMLButtonElement | null>(null);
  const deleteButtons = useRef(new Map<string, HTMLButtonElement>());
  const returnFocusId = useRef<string | null>(null);
  const previousAliasIds = useRef<string[]>(aliases.map((alias) => alias.id));
  const handledDeleteId = useRef<string | null>(null);
  const toggleFocusRef = useRef<{ id: string; element: HTMLButtonElement } | null>(null);

  // Disabling the toggle while its request runs drops focus to the body; once
  // the row is idle again, return focus unless the user moved it elsewhere.
  useEffect(() => {
    const pending = toggleFocusRef.current;
    if (!pending) return;
    if (busyAliases[pending.id]) return;
    toggleFocusRef.current = null;
    if (!pending.element.isConnected) return;
    const active = document.activeElement;
    if (shouldRestoreRowFocus({
      stillBusy: false,
      connected: pending.element.isConnected,
      disabled: pending.element.disabled,
      activeIsBody: !active || active === document.body,
    })) {
      pending.element.focus();
    }
  }, [busyAliases]);

  // Entering the confirm state moves keyboard focus onto the confirm button
  // (kept focusable with aria-disabled while the arm delay runs).
  useEffect(() => {
    if (!pendingDeleteId) return;
    pendingConfirmRef.current?.focus();
  }, [pendingDeleteId]);

  // Leaving the confirm state (Cancel or Escape) restores focus to the row.
  useEffect(() => {
    if (pendingDeleteId) return;
    const id = returnFocusId.current;
    returnFocusId.current = null;
    if (!id) return;
    const target = deleteButtons.current.get(id);
    if (target?.isConnected) target.focus();
  }, [pendingDeleteId]);

  // A successful delete unmounts the row: move focus to the next (or previous)
  // row's Delete button, or to the caller's fallback when the table is empty.
  useEffect(() => {
    const previousIds = previousAliasIds.current;
    previousAliasIds.current = aliases.map((alias) => alias.id);
    if (!deletedAliasId) return;
    if (aliases.some((alias) => alias.id === deletedAliasId)) return;
    if (handledDeleteId.current === deletedAliasId) return;
    handledDeleteId.current = deletedAliasId;
    const active = document.activeElement;
    const focusWasLost = !active || active === document.body || !active.isConnected;
    if (!focusWasLost) return;
    const targetId = nextDeleteFocusTarget(previousIds, deletedAliasId);
    const target = targetId ? deleteButtons.current.get(targetId) : null;
    if (target?.isConnected) target.focus();
    else onDeleteFocusFallback?.();
  }, [aliases, deletedAliasId, onDeleteFocusFallback]);

  const shellsText = (alias: AliasDto) => alias.shells.map((shell) => shellLabel(shell, language)).join(", ") || "—";

  return (
    <div
      className="table-scroll"
      role="region"
      aria-label={t("table.scrollRegion")}
      tabIndex={0}
      aria-busy={searching || undefined}
    >
      <table className="alias-table">
        <colgroup>
          <col className="col-details" />
          <col className="col-name" />
          <col className="col-target" />
          <col className="col-description" />
          <col className="col-tags" />
          <col className="col-status" />
          <col className="col-actions" />
        </colgroup>
        <thead>
          <tr>
            <th scope="col"><span className="visually-hidden">{t("table.detailsHidden")}</span></th>
            <th scope="col">{t("table.name")}</th>
            <th scope="col">{t("table.target")}</th>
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
            const rowBusy = busyAliases[alias.id];
            const toggling = rowBusy === "toggle";
            const deleting = rowBusy === "delete";
            const detailsId = `alias-details-${alias.id}`;
            const env = environmentEntries(alias);
            return (
              <Fragment key={alias.id}>
                <tr className={pending ? "alias-row-pending-delete" : undefined} aria-busy={rowBusy ? true : undefined}>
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
                  <th scope="row" className="cell-name" title={alias.name}>{alias.name}</th>
                  <td className="cell-target" title={alias.executable}>{alias.executable}</td>
                  <td className="cell-description" title={alias.description}>
                    <div className="cell-clamp">{alias.description || "—"}</div>
                  </td>
                  <td className="cell-tags">{alias.tags.length > 0
                    ? <span className="tag-chip-list">{alias.tags.map((tag) => <span className="tag-chip" key={tag}>{tag}</span>)}</span>
                    : "—"}</td>
                  <td>
                    {rowBusy ? (
                      <span className="status-text is-busy" role="status">
                        {t(toggling ? "table.updating" : "table.deleting")}
                      </span>
                    ) : (
                      <span className={`status-text ${alias.enabled ? "is-enabled" : "is-disabled"}`}>{t(alias.enabled ? "table.enabled" : "table.disabled")}</span>
                    )}
                  </td>
                  <td
                    className="alias-actions"
                    onKeyDown={pending ? (event) => {
                      const current = event.currentTarget;
                      const hidden = Boolean(current.closest("[hidden]")) || current.getClientRects().length === 0;
                      if (onCancelDelete && shouldCancelDeleteConfirm({
                        key: event.key,
                        inPendingActions: true,
                        hidden,
                        defaultPrevented: event.defaultPrevented,
                        isComposing: isImeComposing(event),
                        keyCode: event.keyCode,
                      })) {
                        event.preventDefault();
                        returnFocusId.current = alias.id;
                        onCancelDelete();
                      }
                    } : undefined}
                  >
                    {!pending && onToggle && (
                      <button
                        type="button"
                        onClick={(event) => {
                          const button = event.currentTarget;
                          if (document.activeElement === button) {
                            toggleFocusRef.current = { id: alias.id, element: button };
                          }
                          onToggle(alias);
                        }}
                        disabled={Boolean(rowBusy)}
                        aria-busy={toggling || undefined}
                        aria-label={t(alias.enabled ? "table.disableAria" : "table.enableAria", { name: alias.name })}
                      >
                        {t(alias.enabled ? "table.disable" : "table.enable")}
                      </button>
                    )}
                    {!pending && onEdit && (
                      <button
                        type="button"
                        onClick={() => onEdit(alias)}
                        disabled={Boolean(rowBusy)}
                        aria-label={t("table.editAria", { name: alias.name })}
                      >
                        {t("table.edit")}
                      </button>
                    )}
                    {onDelete && (pending ? (
                      <>
                        <button
                          ref={(node) => { if (node && pending) pendingConfirmRef.current = node; }}
                          type="button"
                          className="btn-danger btn-danger-solid"
                          aria-disabled={confirmDeleteDisabled}
                          aria-describedby={confirmDeleteDisabled ? `delete-arming-${alias.id}` : undefined}
                          disabled={deleting}
                          aria-busy={deleting || undefined}
                          onClick={() => { if (!confirmDeleteDisabled) onDelete(alias); }}
                        >
                          {deleting ? t("table.deleting") : confirmDeleteDisabled ? t("table.deleteArming") : t("table.confirmDelete")}
                        </button>
                        {onCancelDelete && (
                          <button
                            type="button"
                            disabled={deleting}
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
                        disabled={Boolean(rowBusy)}
                        aria-label={t("table.deleteAria", { name: alias.name })}
                      >
                        {t("table.delete")}
                      </button>
                    ))}
                  </td>
                </tr>
                {expanded && (
                  <tr key={`${alias.id}-details`} id={detailsId} className="alias-details-row">
                    <td colSpan={7}>
                      <dl className="detail-grid">
                        <dt>{t("detail.description")}</dt><dd>{alias.description || "—"}</dd>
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
                          ? <ul className="detail-env">{env.map(([key, value]) => <li key={key}><code>{key}</code> = <code>{environmentDisplayValue(key, value)}</code></li>)}</ul>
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
