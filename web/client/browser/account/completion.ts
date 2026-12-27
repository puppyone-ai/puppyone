import type { SupabaseClient } from '@supabase/supabase-js';
import { completeDelegatedSession } from './handoff';
import { authEvent } from './events';
import { admitAccount, type AccountTarget, type InitializeSignIn } from '../../bindings/account';
import { currentLogin } from '../../bindings/loginLease';

export function createLoginCoordinator({
  client,
  target,
  initialize,
  clear,
}: {
  client: SupabaseClient;
  target: AccountTarget;
  initialize: InitializeSignIn;
  clear?: () => void;
}) {
  // React can keep this coordinator across a sign-out on the same route.
  // A delegated attempt is independent of any change to the Web session.
  let completion: { result: Promise<string>; login: AbortSignal } | undefined;
  return {
    finish(): Promise<string> {
      const login = currentLogin();
      if (completion && (target.kind !== 'web' || login === completion.login)) return completion.result;
      const result = (async () => {
        admitAccount('account.readSession');
        const { data, error } = await client.auth.getSession();
        if (target.kind === 'web') login.throwIfAborted();
        if (error || !data.session)
          throw new Error('Sign-in succeeded but no session was returned.');
        authEvent('identity_verified', target.kind);
        if (target.kind !== 'web') {
          if (!clear) throw new Error('Delegated sign-in context is unavailable.');
          return completeDelegatedSession(target, data.session, clear);
        }
        const token = data.session.access_token;
        const destination = await target.destination(() => initialize(token, login));
        login.throwIfAborted();
        return destination;
      })();
      completion = { result, login };
      // A late failure must not erase a later login's in-flight operation.
      result.catch(() => {
        if (completion?.result === result) completion = undefined;
      });
      return result;
    },
  };
}
