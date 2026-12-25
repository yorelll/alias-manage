import { useState } from "react";
import { toggleTag } from "../lib";
import { useI18n } from "../language";

/** Tags shown before the facet collapses; keeps the first screen usable. */
const VISIBLE_TAG_LIMIT = 8;

export function TagFacet({ counts, selected, onChange, disabled = false }: { counts: Record<string, number>; selected: string[]; onChange: (tags: string[]) => void; disabled?: boolean }) {
  const { t } = useI18n();
  const [showAll, setShowAll] = useState(false);
  const entries = Object.entries(counts);
  const collapsible = entries.length > VISIBLE_TAG_LIMIT;
  // Collapsed view keeps selected tags visible so an active filter can always
  // be toggled off without expanding the facet first.
  const visible = showAll || !collapsible
    ? entries
    : entries.filter(([tag], index) => index < VISIBLE_TAG_LIMIT || selected.includes(tag));
  return (
    <div className="tag-facet" role="group" aria-label={t("aliases.tagFilters")}>
      {visible.map(([tag, count]) => {
        const active = selected.includes(tag);
        return (
          <button
            type="button"
            className={active ? "selected" : undefined}
            key={tag}
            aria-pressed={active}
            disabled={disabled}
            onClick={() => onChange(toggleTag(selected, tag))}
          >
            {tag} ({count})
          </button>
        );
      })}
      {collapsible && (
        <button
          type="button"
          className="tag-facet-toggle"
          aria-expanded={showAll}
          disabled={disabled}
          onClick={() => setShowAll((value) => !value)}
        >
          {showAll ? t("tagFacet.showFewer") : t("tagFacet.showAll", { count: entries.length })}
        </button>
      )}
    </div>
  );
}
