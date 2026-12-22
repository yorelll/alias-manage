import { useId, useState } from "react";
import { isImeComposing, normalizeTags } from "../lib";
import { useI18n } from "../language";
import { Icon } from "./Icon";

interface TagInputProps {
  tags: string[];
  suggestions: string[];
  onChange: (tags: string[]) => void;
  label?: string;
  id?: string;
}

export function TagInput({ tags, suggestions, onChange, label, id }: TagInputProps) {
  const { t } = useI18n();
  const text = label ?? t("wizard.tags");
  const generatedId = useId();
  const inputId = id ?? generatedId;
  const listId = `${inputId}-suggestions`;
  const [value, setValue] = useState("");
  const add = () => {
    if (!value.trim()) {
      setValue("");
      return;
    }
    const next = normalizeTags([...tags, value]);
    setValue("");
    onChange(next);
  };
  return (
    <div className="tag-input">
      <label htmlFor={inputId}>{text}</label>
      <div className="tag-chip-list">
        {tags.map((tag) => (
          <button
            type="button"
            key={tag}
            aria-label={`${t("common.remove")} ${tag}`}
            onClick={() => onChange(tags.filter((current) => current !== tag))}
          >
            {tag}
            <Icon name="x" size={12} />
          </button>
        ))}
      </div>
      <input
        id={inputId}
        name="tag-input"
        aria-label={text}
        value={value}
        list={listId}
        placeholder={t("wizard.tagPlaceholder")}
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        onChange={(event) => setValue(event.target.value)}
        onBlur={add}
        onKeyDown={(event) => {
          if (isImeComposing(event)) return;
          if (event.key === "Enter" || event.key === ",") {
            event.preventDefault();
            add();
          }
        }}
      />
      <datalist id={listId}>
        {suggestions.map((tag) => <option key={tag} value={tag} />)}
      </datalist>
    </div>
  );
}
