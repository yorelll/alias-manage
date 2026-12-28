import { useI18n } from "../language";
import { Icon } from "./Icon";
import { InfoTip } from "./InfoTip";
import { Switch } from "./Switch";

export function SearchBar({ query, fuzzy, limit, onChange, disabled = false }: { query: string; fuzzy: boolean; limit: number; onChange: (value: { query: string; fuzzy: boolean; limit: number }) => void; disabled?: boolean }) {
  const { t } = useI18n();
  return (
    <div className="search-bar">
      <label className="search-label" htmlFor="alias-search-input">{t("aliases.search")}</label>
      <span className="search-field">
        <Icon name="search" size={16} className="search-icon" />
        <input
          id="alias-search-input"
          name="alias-search"
          type="search"
          aria-label={t("aliases.search")}
          value={query}
          onChange={(event) => onChange({ query: event.target.value, fuzzy, limit })}
          placeholder={t("aliases.searchPlaceholder")}
          disabled={disabled}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
        />
        {query && !disabled && (
          <button
            type="button"
            className="icon-button search-clear"
            aria-label={t("aliases.searchClear")}
            title={t("aliases.searchClear")}
            onClick={() => onChange({ query: "", fuzzy, limit })}
          >
            <Icon name="x" size={14} />
          </button>
        )}
      </span>
      <div className="fuzzy-toggle">
        <span className="switch-label">{t("aliases.fuzzy")}</span>
        <Switch
          checked={fuzzy}
          label={t("aliases.fuzzy")}
          name="alias-search-fuzzy"
          size="sm"
          disabled={disabled}
          onChange={(checked) => onChange({ query, fuzzy: checked, limit })}
        />
        <InfoTip label={t("aliases.fuzzyHint")} text={t("aliases.fuzzyHint")} />
      </div>
    </div>
  );
}

export default SearchBar;
