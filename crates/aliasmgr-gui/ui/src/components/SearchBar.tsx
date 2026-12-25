import { useI18n } from "../language";

export function SearchBar({ query, fuzzy, limit, onChange, disabled = false }: { query: string; fuzzy: boolean; limit: number; onChange: (value: { query: string; fuzzy: boolean; limit: number }) => void; disabled?: boolean }) {
  const { t } = useI18n();
  return (
    <div className="search-bar">
      <label className="search-label" htmlFor="alias-search-input">{t("aliases.search")}</label>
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
      <label>
        <input type="checkbox" name="alias-search-fuzzy" checked={fuzzy} disabled={disabled} onChange={(event) => onChange({ query, fuzzy: event.target.checked, limit })} />
        {" "}{t("aliases.fuzzy")}
      </label>
    </div>
  );
}
