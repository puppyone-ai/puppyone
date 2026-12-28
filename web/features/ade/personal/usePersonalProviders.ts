import { useEffect, useRef, useState } from 'react';
import type { PersonalSession } from '@/client/application/personal/session';
import type { Chat } from '@/client/application/personal/directory';
import { SessionReads } from '@/client/application/personal/resources';
import type { AdeMessageKey } from '../i18n';

import type { Catalog } from '@/client/application/personal/session';

const catalogs = new WeakMap<PersonalSession, SessionReads<Catalog>>();
const full = '';

function catalogFor(client: PersonalSession) {
  let reads = catalogs.get(client);
  if (!reads) {
    reads = new SessionReads<Catalog>(16);
    catalogs.set(client, reads);
  }
  return reads;
}

function reason(catalog: Catalog | undefined, id: string): AdeMessageKey {
  const state = [catalog?.runtimeReadiness?.code, catalog?.runtimeReadiness?.status,
    catalog?.agentList?.find(row => row.id === id)?.availability].join(' ');
  if (/not.installed|not.found|missing/i.test(state)) return 'device.notInstalled';
  if (/sign.in|login|auth/i.test(state)) return 'device.signIn';
  return 'device.agentUnavailable';
}

export function usePersonalProviders(client?: PersonalSession, chat?: Chat) {
  const [snapshot, update] = useState<{ client: PersonalSession; id: string; pending: boolean; error?: AdeMessageKey }>();
  const [version, retry] = useState(0);
  const lastRefresh = useRef(0);
  const id = chat?.providerId || full;
  const reads = client && catalogFor(client);
  const active = snapshot?.client === client && snapshot?.id === id ? snapshot : undefined;
  const all = reads?.peek(full)?.providers ?? [];
  const match = reads?.peek(id)?.providers.find(p => p.id === id);
  const providers = match ? [match, ...all.filter(p => p.id !== id)] : all;

  useEffect(() => {
    if (!client || !reads) return;
    let live = true;
    const refresh = version !== lastRefresh.current;
    lastRefresh.current = version;
    // Start the picker in parallel with directory reads. New chat, switching
    // sessions and computer refreshes share one full discovery per connection.
    const load = (key: string, force: boolean) => {
      if (!force && reads.peek(key)) return Promise.resolve(reads.peek(key)!);
      return reads.read(key, () => client.inspect(key, force), force);
    };
    update({ client, id, pending: true });
    const resolve = async () => {
      const result = await load(id, refresh);
      if (!live) return;
      const available = (value: Catalog) => value.providers.some(item => !id || item.id === id);
      if (available(result)) return;
      // A single-runtime lookup on some Hosts can be empty even with a
      // populated catalog. Never substitute a different runtime on a reply.
      if (id && available(await load(full, refresh))) return;
      return reason(id && result.runtimeReadiness ? result : reads.peek(full), id);
    };
    void resolve().then(error => {
      if (live) update({ client, id, pending: false, error });
    }).catch(() => {
      if (live) update({ client, id, pending: false, error: 'device.modelsFailed' });
    });
    return () => { live = false; };
  }, [client, reads, id, version]);
  return { providers, loadingProviders: !active || active.pending, providerError: active?.error,
    refreshProviders: () => retry(n => n + 1) };
}
