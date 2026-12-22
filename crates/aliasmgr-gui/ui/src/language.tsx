import { createContext, useContext, useRef } from "react";
import type { Language, TranslationKey } from "./i18n";
import { DEFAULT_LANGUAGE, t as translate } from "./i18n";

export interface I18nContextValue {
  language: Language;
  setLanguage: (language: Language) => void;
  t: (key: TranslationKey, params?: Record<string, string | number>) => string;
}

/**
 * Default context keeps components renderable in isolation: English until the
 * application shell loads the persisted setting from `config_get`.
 */
export const I18nContext = createContext<I18nContextValue>({
  language: DEFAULT_LANGUAGE,
  setLanguage: () => {},
  t: (key, params) => translate(DEFAULT_LANGUAGE, key, params),
});

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}

export interface LatestI18n {
  /** Current language at call time, not the render that started an action. */
  language: () => Language;
  /** Translate with the current language at call time. */
  t: (key: TranslationKey, params?: Record<string, string | number>) => string;
}

/**
 * Stable accessor for async continuations (slow IPC, clipboard): when a
 * request settles after the user switched language, notices, errors and
 * announcements are rendered in the current language instead of the language
 * captured when the action started.
 */
export function useLatestI18n(): LatestI18n {
  const { language, t } = useI18n();
  const current = useRef({ language, t });
  current.current = { language, t };
  const latest = useRef<LatestI18n>({
    language: () => current.current.language,
    t: (key, params) => current.current.t(key, params),
  });
  return latest.current;
}
