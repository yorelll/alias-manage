import { Fragment, useEffect, useRef, useState } from "react";
import type { AliasDto, AliasRowAction } from "../lib";
import {
  environmentDisplayValue,
  nextDeleteFocusTarget,
  pathModeLabel,
  pathOriginLabel,
  restrictionModeLabel,
  shellLabel,
  shouldRestoreRowFocus,
  targetTypeLabel,
} from "../lib";
import { useI18n } from "../language";
import { Icon } from "./Icon";
import { Menu } from "./Menu";
import { Modal, ModalFooter, ModalHeader } from "./Modal";
import { Switch } from "./Switch";

interface AliasTableProps {
  aliases: AliasDto[];
  onEdit?: (alias: AliasDto) => void;
  onToggle?: (alias: AliasDto) => void;
  /** Requests the delete confirmation; the parent owns the AlertDialog. */
  onDelete?: (alias: AliasDto) => void;
  /** Id of the alias most recently deleted; used to place focus after removal. */
  deletedAliasId?: string | null;
  /** Focus fallback when the deleted row leaves no sibling to land on. */
  onDeleteFocusFallback?: () => void;
  /** Row actions currently in flight, keyed by alias id. */
  busyAliases?: Record<string, AliasRowAction>;
  /** True while a filter/search request is in flight and old rows stay visible. */
  searching?: boolean;
}

const TAG_PREVIEW_LIMIT = 2;

function environmentEntries(alias: AliasDto): Array<[string, string]> {
  return Object.entries(alias.environment ?? {});
}

/**
 * Right-side read-only details sheet for one alias. Replaces the old in-table
 * Details column so the name column can never be overlapped by a button.
 */
export function AliasDetailsSheet({
  alias,
  onClose,
  onEdit,
}: {
  alias: AliasDto;
  onClose: () => void;
  onEdit?: (alias: AliasDto) => void;
}) {
  const { language, t } = useI18n();
  const env = environmentEntries(alias);
  const shells = alias.shells.map((shell) => shellLabel(shell, language)).join(", ") || "—";
  return (
    <Modal
      variant="sheet"
      labelledBy="alias-details-title"
      describedBy="alias-details-desc"
      onRequestClose={onClose}
      testId="alias-details-sheet"
      className="details-sheet"
    >
      <ModalHeader
        id="alias-details-title"
        title={alias.name}
        description={t("table.detailsSheetTitle")}
        descriptionId="alias-details-desc"
        closeLabel={t("table.closeDetails")}
        onClose={onClose}
      />
      <div className="modal-body">
        <dl className="detail-grid">
          <dt>{t("detail.description")}</dt><dd>{alias.description || "—"}</dd>
          <dt>{t("detail.targetType")}</dt><dd>{targetTypeLabel(alias.target_type, language)}</dd>
          <dt>{t("detail.shells")}</dt><dd>{shells}</dd>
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
        </dl>
        <details className="detail-technical">
          <summary>{t("detail.technicalDetails")}</summary>
          <dl className="detail-grid">
            <dt>{t("detail.pathMode")}</dt><dd>{pathModeLabel(alias.path_mode, language)}</dd>
            <dt>{t("detail.pathOrigin")}</dt><dd>{pathOriginLabel(alias.path_origin, language)}</dd>
            <dt>{t("detail.revision")}</dt><dd>{alias.revision}</dd>
            <dt>{t("detail.id")}</dt><dd className="mono">{alias.id}</dd>
          </dl>
        </details>
      </div>
      <ModalFooter>
        <button type="button" className="btn-secondary" onClick={onClose}>{t("common.close")}</button>
        {onEdit && (
          <button type="button" className="btn-primary" onClick={() => onEdit(alias)}>
            <Icon name="edit" size={14} />
            <span>{t("table.editFromSheet")}</span>
          </button>
        )}
      </ModalFooter>
    </Modal>
  );
}

export function AliasTable({
  aliases,
  onEdit,
  onToggle,
  onDelete,
  deletedAliasId,
  onDeleteFocusFallback,
  busyAliases = {},
  searching = false,
}: AliasTableProps) {
  const { language, t } = useI18n();
  const [detailsId, setDetailsId] = useState<string | null>(null);
  const previousAliasIds = useRef<string[]>(aliases.map((alias) => alias.id));
  const handledDeleteId = useRef<string | null>(null);
  const toggleFocusRef = useRef<{ id: string; element: HTMLButtonElement } | null>(null);
  const rowActionButtons = useRef(new Map<string, HTMLButtonElement>());
  const detailsAlias = detailsId ? aliases.find((alias) => alias.id === detailsId) ?? null : null;

  // Disabling the switch while its request runs drops focus to the body; once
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

  // The alias being viewed may disappear after an edit/delete: close the sheet.
  useEffect(() => {
    if (detailsId && !aliases.some((alias) => alias.id === detailsId)) setDetailsId(null);
  }, [aliases, detailsId]);

  // A successful delete unmounts the row and the dialog opener: move focus to
  // the next row's action button (or the previous one), falling back to the
  // caller's heading target when no sibling row remains.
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
    const target = targetId ? rowActionButtons.current.get(targetId) : null;
    if (target?.isConnected) target.focus();
    else onDeleteFocusFallback?.();
  }, [aliases, deletedAliasId, onDeleteFocusFallback]);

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
          <col className="col-name" />
          <col className="col-description" />
          <col className="col-tags" />
          <col className="col-status" />
          <col className="col-actions" />
        </colgroup>
        <thead>
          <tr>
            <th scope="col">{t("table.name")}</th>
            <th scope="col">{t("table.description")}</th>
            <th scope="col">{t("table.tags")}</th>
            <th scope="col">{t("table.status")}</th>
            <th scope="col" className="cell-actions-head">{t("table.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {aliases.map((alias) => {
            const rowBusy = busyAliases[alias.id];
            const toggling = rowBusy === "toggle";
            const extraTags = alias.tags.length - TAG_PREVIEW_LIMIT;
            return (
              <Fragment key={alias.id}>
                <tr aria-busy={rowBusy ? true : undefined} data-alias-id={alias.id}>
                  <th scope="row" className="cell-name">
                    <button
                      type="button"
                      className="alias-name-button"
                      onClick={() => setDetailsId(alias.id)}
                      aria-label={t("table.showDetails", { name: alias.name })}
                      aria-haspopup="dialog"
                    >
                      <span className="alias-name-text" title={alias.name}>{alias.name}</span>
                      <Icon name="chevron-right" size={14} className="alias-name-chevron" />
                    </button>
                    <span className="cell-target mono" title={alias.executable} aria-label={t("table.target")}>{alias.executable}</span>
                  </th>
                  <td className="cell-description" title={alias.description}>
                    <div className="cell-clamp">{alias.description || "—"}</div>
                  </td>
                  <td className="cell-tags">
                    {alias.tags.length > 0 ? (
                      <span className="tag-chip-list">
                        {alias.tags.slice(0, TAG_PREVIEW_LIMIT).map((tag) => (
                          <span className="tag-chip" key={tag} title={tag}>{tag}</span>
                        ))}
                        {extraTags > 0 && (
                          <span
                            className="tag-chip tag-chip-more"
                            title={alias.tags.join(", ")}
                            aria-label={t("table.tagsOverflowAria", { name: alias.name })}
                          >+{extraTags}</span>
                        )}
                      </span>
                    ) : "—"}
                  </td>
                  <td className="cell-status">
                    {onToggle && (
                      <span className="status-switch" title={t(alias.enabled ? "table.enabled" : "table.disabled")}>
                        <Switch
                          checked={alias.enabled}
                          label={t("table.enabledSwitchAria", { name: alias.name })}
                          busy={toggling}
                          disabled={Boolean(rowBusy)}
                          size="sm"
                          onClick={(event) => {
                            const button = event.currentTarget;
                            if (document.activeElement === button) {
                              toggleFocusRef.current = { id: alias.id, element: button };
                            }
                          }}
                          onChange={() => onToggle(alias)}
                        />
                      </span>
                    )}
                    {rowBusy && (
                      <span className="visually-hidden" role="status">
                        {t(toggling ? "table.updating" : "table.deleting")}
                      </span>
                    )}
                  </td>
                  <td className="alias-actions">
                    {onEdit && (
                      <button
                        ref={(node) => {
                          if (node) rowActionButtons.current.set(alias.id, node);
                          else rowActionButtons.current.delete(alias.id);
                        }}
                        type="button"
                        className="icon-button row-action-edit"
                        onClick={() => onEdit(alias)}
                        disabled={Boolean(rowBusy)}
                        aria-label={t("table.editAria", { name: alias.name })}
                        title={t("table.edit")}
                      >
                        <Icon name="edit" size={15} />
                      </button>
                    )}
                    {(onEdit || onDelete) && (
                      <Menu
                        label={t("table.rowMenuAria", { name: alias.name })}
                        disabled={Boolean(rowBusy)}
                        busy={toggling || rowBusy === "delete"}
                        items={[
                          ...(onEdit ? [{
                            id: "edit",
                            label: t("table.edit"),
                            icon: "edit" as const,
                            onSelect: () => onEdit(alias),
                          }] : []),
                          ...(onDelete ? [{
                            id: "delete",
                            label: t("table.delete"),
                            icon: "trash" as const,
                            danger: true,
                            disabled: Boolean(rowBusy),
                            onSelect: () => onDelete(alias),
                          }] : []),
                        ]}
                      />
                    )}
                  </td>
                </tr>
              </Fragment>
            );
          })}
        </tbody>
      </table>
      {detailsAlias && (
        <AliasDetailsSheet
          alias={detailsAlias}
          onClose={() => setDetailsId(null)}
          onEdit={onEdit ? (alias) => { setDetailsId(null); onEdit(alias); } : undefined}
        />
      )}
    </div>
  );
}

export default AliasTable;
