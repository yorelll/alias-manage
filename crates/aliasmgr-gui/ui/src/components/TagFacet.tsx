import { useEffect, useId, useRef, useState } from "react";
import { isImeComposing, toggleTag } from "../lib";
import { useI18n } from "../language";
import { Icon } from "./Icon";

/**
 * Tags filter popover: trigger shows the selected count; the popover has a
 * search box and a checkbox list with counts, plus Clear/Done actions.
 */
export function TagFacet({ counts, selected, onChange, disabled = false }: { counts: Record<string, number>; selected: string[]; onChange: (tags: string[]) => void; disabled?: boolean }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const rootRef = useRef<HTMLDivElement | null>(null);
  const searchRef = useRef<HTMLInputElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverId = useId();
  const entries = Object.entries(counts).sort((a, b) => a[0].localeCompare(b[0]));
  const visible = filter.trim()
    ? entries.filter(([tag]) => tag.toLowerCase().includes(filter.trim().toLowerCase()))
    : entries;

  useEffect(() => {
    if (!open) return;
    searchRef.current?.focus();
    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || isImeComposing(event)) return;
      if (event.key !== "Escape") return;
      // A modal dialog owns Escape while it is open; never close (or pull
      // focus to) the background tag popover and swallow the dialog's Escape.
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      setOpen(false);
      triggerRef.current?.focus();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div className="tag-facet tag-filter" ref={rootRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`btn-secondary tag-filter-trigger${selected.length > 0 ? " is-active" : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? popoverId : undefined}
        aria-label={t("aliases.tagsFilterAria")}
        disabled={disabled}
        onClick={() => setOpen((value) => !value)}
      >
        <Icon name="tag" size={14} />
        <span>{t("aliases.tagsFilter")}</span>
        {selected.length > 0 && <span className="filter-count">{selected.length}</span>}
        <Icon name="chevron-down" size={12} />
      </button>
      {open && (
        <div className="filter-popover tag-facet-popover" id={popoverId} role="dialog" aria-label={t("aliases.tagFilters")}>
          <div className="filter-popover-search">
            <Icon name="search" size={14} />
            <input
              ref={searchRef}
              type="search"
              aria-label={t("aliases.tagsFilterSearch")}
              placeholder={t("aliases.tagsFilterSearch")}
              value={filter}
              onChange={(event) => setFilter(event.target.value)}
              autoComplete="off"
              spellCheck={false}
            />
          </div>
          <div className="tag-facet" role="group" aria-label={t("aliases.tagFilters")}>
            {visible.length === 0 ? (
              <p className="hint">{entries.length === 0 ? t("aliases.tagsFilterEmpty") : t("aliases.noMatches")}</p>
            ) : visible.map(([tag, count]) => {
              const active = selected.includes(tag);
              return (
                <label className="tag-option" key={tag}>
                  <input
                    type="checkbox"
                    checked={active}
                    disabled={disabled}
                    onChange={() => onChange(toggleTag(selected, tag))}
                  />
                  <span className="tag-option-name">{tag}</span>
                  <span className="tag-option-count">{count}</span>
                </label>
              );
            })}
          </div>
          <div className="filter-popover-actions">
            <button
              type="button"
              className="btn-ghost btn-sm"
              onClick={() => onChange([])}
              disabled={disabled || selected.length === 0}
            >{t("aliases.tagsFilterClear")}</button>
            <button
              type="button"
              className="btn-primary btn-sm"
              onClick={() => {
                setOpen(false);
                triggerRef.current?.focus();
              }}
            >
              {t("aliases.tagsFilterDone")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

export default TagFacet;
