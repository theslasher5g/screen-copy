import { createContext, useContext } from 'react';
import de from './de.json';
import en from './en.json';

export type Lang = 'de' | 'en';
export type MessageKey = keyof typeof de;

// German is the source of truth; the English file must provide the same keys
// (checked by the type below and by i18n.test.ts at runtime).
const en_: Record<MessageKey, string> = en;
const catalogs: Record<Lang, Record<MessageKey, string>> = { de, en: en_ };

export function translate(
  lang: Lang,
  key: MessageKey,
  params: Record<string, string | number> = {},
): string {
  const template = catalogs[lang][key];
  // Plain string substitution only: the result is rendered as text by React,
  // never as HTML.
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    name in params ? String(params[name]) : match,
  );
}

export interface I18n {
  lang: Lang;
  setLang: (lang: Lang) => void;
  t: (key: MessageKey, params?: Record<string, string | number>) => string;
}

export const I18nContext = createContext<I18n | null>(null);

export function useI18n(): I18n {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error('useI18n outside of I18nContext');
  return ctx;
}

export const catalogsForTest = catalogs;
