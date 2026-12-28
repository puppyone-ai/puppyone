import {
  getWorkspacePreferences, resolveAdeLanguage, type AdeLanguage, type ResolvedAdeLanguage,
} from '@/client/application/preferences';
import { ADE_EN, ADE_ZH, type AdeMessageKey } from './catalog';

export type { AdeMessageKey } from './catalog';
export { resolveAdeLanguage, type ResolvedAdeLanguage } from '@/client/application/preferences';

const WIDE = /[　-ヿ㐀-䶿一-鿿가-힯豈-﫿＀-￯]/;

/** Desktop `localization::cjk_spaced`. */
export function cjkSpaced(name: string, lang: ResolvedAdeLanguage): string {
  const trimmed = name.trim();
  if (lang !== 'zh' || !trimmed) return trimmed;
  const first = trimmed[0];
  const last = trimmed[trimmed.length - 1];
  return `${WIDE.test(first) ? '' : ' '}${trimmed}${WIDE.test(last) ? '' : ' '}`;
}

export type AdeParams = Record<string, string | number>;

export function translateAde(lang: ResolvedAdeLanguage, key: AdeMessageKey, params?: AdeParams): string {
  const template = (lang === 'zh' ? ADE_ZH[key] : undefined) ?? ADE_EN[key];
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    if (value === undefined) return match;
    return name === 'computer' ? cjkSpaced(String(value), lang) : String(value);
  });
}

/** The current language outside React (stores, toasts). */
export function currentAdeLanguage(preference: AdeLanguage): ResolvedAdeLanguage {
  return resolveAdeLanguage(preference);
}

/** `t` outside React: stores, toasts and helpers read the language when they speak. */
export function adeT(key: AdeMessageKey, params?: AdeParams): string {
  return translateAde(currentAdeLanguage(getWorkspacePreferences().adeLanguage), key, params);
}
