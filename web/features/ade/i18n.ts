'use client';

/**
 * ADE View strings in English and Simplified Chinese. Wording follows the
 * desktop catalogs (`puppy-one-rust/assets/native-locales/{en,zh-Hans}.json`)
 * wherever the desktop has the same sentence, so both apps read alike.
 *
 * `t(key, params)` fills `{name}` placeholders. Computer names go through
 * {@link cjkSpaced} first: Chinese templates write `{computer}` without
 * spaces and Latin names get one on each side (`在 Trash can 上`).
 */
import { useCallback, useSyncExternalStore } from 'react';
import { useWorkspacePreferences, resolveAdeLanguage } from '@/lib/workspacePreferences';
import { translateAde, type AdeMessageKey, type AdeParams } from '@/client/application/localization/messages';
export * from '@/client/application/localization/messages';

function browserLanguages(): readonly string[] {
  if (typeof navigator === 'undefined') return [];
  return navigator.languages?.length ? navigator.languages : [navigator.language];
}

const subscribeLanguages = (listener: () => void) => {
  if (typeof window === 'undefined') return () => {};
  window.addEventListener('languagechange', listener);
  return () => window.removeEventListener('languagechange', listener);
};
const languagesKey = () => browserLanguages().join(',');

export function useAdeI18n() {
  const { adeLanguage } = useWorkspacePreferences();
  const languages = useSyncExternalStore(subscribeLanguages, languagesKey, () => '');
  const lang = resolveAdeLanguage(adeLanguage, languages ? languages.split(',') : []);
  const t = useCallback((key: AdeMessageKey, params?: AdeParams) => translateAde(lang, key, params), [lang]);
  return { lang, t };
}
