import { toggleTag } from "../lib";
import { useI18n } from "../language";

export function TagFacet({ counts, selected, onChange }: { counts: Record<string, number>; selected: string[]; onChange: (tags: string[]) => void }) {
  const { t } = useI18n();
  return (
    <div className="tag-facet" role="group" aria-label={t("aliases.tagFilters")}>
      {Object.entries(counts).map(([tag, count]) => {
        const active = selected.includes(tag);
        return (
          <button
            type="button"
            className={active ? "selected" : undefined}
            key={tag}
            aria-pressed={active}
            onClick={() => onChange(toggleTag(selected, tag))}
          >
            {tag} ({count})
          </button>
        );
      })}
    </div>
  );
}
