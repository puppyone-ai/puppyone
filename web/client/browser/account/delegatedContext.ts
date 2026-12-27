import { admitAccount } from '../../bindings/account';
import { createClient, type SupabaseClient } from '@supabase/supabase-js';
import type { DelegatedTarget } from '../../bindings/account';

type Attempt = { createdAt: number; proof: string };

/**
 * Per-attempt, sessionStorage-backed Supabase context for a delegated client.
 * It never reads, refreshes or replaces the Cloud Web cookie session; the
 * resulting session is handed to the delegated client and then discarded.
 */
export function createDelegatedContext({
  target,
  url,
  key,
  storage,
  now = Date.now(),
  returning = false,
}: {
  target: DelegatedTarget;
  url: string;
  key: string;
  storage: Storage;
  now?: number;
  returning?: boolean;
}) {
  admitAccount('account.delegated');
  const { kind: delegated, state } = target;
  const namespace = `puppyone:${delegated}-auth:${state}`;
  const attemptKey = `${namespace}:attempt`;
  const authKey = `${namespace}:session`;
  let attempt: Attempt | null = null;
  try {
    attempt = JSON.parse(storage.getItem(attemptKey) ?? 'null');
  } catch {
    /* reject or replace below */
  }
  const valid =
    attempt &&
    Number.isFinite(attempt.createdAt) &&
    now >= attempt.createdAt &&
    now - attempt.createdAt < target.attemptTTL &&
    /^[a-f0-9]{64}$/.test(attempt.proof);
  if (!valid) {
    if (returning || attempt) {
      clearTemporaryStorage(storage, namespace);
      throw new Error(target.expired);
    }
    const bytes = crypto.getRandomValues(new Uint8Array(32));
    attempt = {
      createdAt: now,
      proof: Array.from(bytes, b => b.toString(16).padStart(2, '0')).join(''),
    };
    storage.setItem(attemptKey, JSON.stringify(attempt));
  }
  const client = createClient(url, key, {
    auth: {
      flowType: 'pkce',
      persistSession: true,
      autoRefreshToken: false,
      detectSessionInUrl: false,
      storage,
      storageKey: authKey,
    },
  });
  return {
    client,
    proof: attempt!.proof,
    clear: () => clearDelegatedContext(client, storage, namespace),
  };
}

export function clearDelegatedContext(client: SupabaseClient, storage: Storage, namespace: string) {
  client.auth.stopAutoRefresh();
  // Clear only this temporary context. signOut() would revoke the session
  // already transferred to the delegated client, while Web cookies must remain untouched.
  clearTemporaryStorage(storage, namespace);
}

function clearTemporaryStorage(storage: Storage, namespace: string) {
  const keys = Array.from({ length: storage.length }, (_, index) => storage.key(index));
  for (const key of keys) if (key?.startsWith(`${namespace}:`)) storage.removeItem(key);
}
