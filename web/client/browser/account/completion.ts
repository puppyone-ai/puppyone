import type { Session, SupabaseClient } from '@supabase/supabase-js';
import { isDelegatedIntent, type LoginIntent } from '@/client/application/account/login-intent';
import { completeDelegatedSession } from './handoff';
import { authEvent } from '@/client/application/account/auth-errors';
import { admitAccount } from '../../bindings/account';
import { readyPlan } from '../../bindings/operations';
import { currentLogin } from '../../application/login';
import { loginDestination } from '../../application/account/destination';
import { apiDestination } from '../http';

async function initializeWeb(session: Session, next: string | null) {
  const plan = readyPlan(['account.initialize'], 'login');
  const login = currentLogin();
  const destination = await loginDestination(next, () => fetch(apiDestination(plan.endpoint), {
    method: plan.method,
    headers: { Authorization: `Bearer ${session.access_token}` },
    cache: 'no-store', redirect: 'error', signal: AbortSignal.any([login, AbortSignal.timeout(30_000)]),
  }));
  login.throwIfAborted();
  return destination;
}

export function createLoginCoordinator({
  client,
  intent,
  clear,
}: {
  client: SupabaseClient;
  intent: LoginIntent;
  clear?: () => void;
}) {
  let completion: Promise<string> | null = null;
  return {
    finish(): Promise<string> {
      if (completion) return completion;
      completion = (async () => {
        admitAccount('account.readSession');
        const login = currentLogin();
        const { data, error } = await client.auth.getSession();
        if (!isDelegatedIntent(intent)) login.throwIfAborted();
        if (error || !data.session)
          throw new Error('Sign-in succeeded but no session was returned.');
        authEvent('identity_verified', intent.kind);
        if (isDelegatedIntent(intent)) {
          if (!clear) throw new Error('Delegated sign-in context is unavailable.');
          return completeDelegatedSession(intent, data.session, clear);
        }
        return initializeWeb(data.session, intent.next);
      })();
      // A failed attempt remains visible; a deliberate retry can run again.
      completion.catch(() => {
        completion = null;
      });
      return completion;
    },
  };
}
