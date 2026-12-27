import { createDelegatedContext } from './delegatedContext';
import type { Session } from '@supabase/supabase-js';
import { attachWebAccount, initialAccount, watchAccount } from '../credentials';
import { accountActions } from './actions';
import { admitAccount, type AccountTarget, type InitializeSignIn } from '../../bindings/account';
import { authEvent } from './events';
import { createLoginCoordinator } from './completion';

let viewRevision = 0;

// Keep SDK sessions, OAuth refresh credentials and JWTs inside the browser adapter.
function profile(session: Session | null) {
  if (!session) return null;
  const { id, email, is_anonymous, user_metadata: metadata } = session.user;
  const fields = ['name', 'full_name', 'avatar_url', 'avatarUrl', 'picture'];
  const user_metadata = Object.fromEntries(fields.filter(field => typeof metadata?.[field] === 'string')
    .map(field => [field, metadata[field] as string]));
  return { user: { id, email, is_anonymous, user_metadata }, revision: ++viewRevision };
}

export type AccountSession = NonNullable<ReturnType<typeof profile>>;

export function createBrowserLogin(storage: Storage, target: AccountTarget, initialize: InitializeSignIn) {
  const url = process.env.NEXT_PUBLIC_SUPABASE_URL;
  const key = process.env.NEXT_PUBLIC_SUPABASE_ANON_KEY;
  if (!url || !key) throw new Error('Supabase is not configured');
  const temporary = target.kind === 'web' ? null : createDelegatedContext({ target, url, key, storage });
  const client = temporary?.client ?? attachWebAccount(url, key);
  const coordinator = createLoginCoordinator({ client, target, initialize, clear: temporary?.clear });
  return {
    ...accountActions(client, !temporary),
    watch(listener: (session: AccountSession | null) => void) {
      if (!temporary) return watchAccount(value => listener(profile(value)));
      admitAccount('account.subscribe');
      const subscription = client.auth.onAuthStateChange((_event, next) => listener(profile(next)));
      return () => subscription.data.subscription.unsubscribe();
    },
    async session() {
      if (!temporary) return profile(await initialAccount());
      admitAccount('account.readSession');
      const { data, error } = await client.auth.getSession();
      if (error) throw error;
      return profile(data.session);
    },
    finish: coordinator.finish,
    async beginOAuth(provider: 'google' | 'github', redirectTo: string) {
      admitAccount('account.beginOAuth');
      authEvent('login_started', target.kind, provider);
      if (target.kind !== 'web') {
        // The delegated client owns the verifier; authorize with its challenge.
        const authorize = new URL('/auth/v1/authorize', url);
        authorize.search = new URLSearchParams({ provider,
          redirect_to: redirectTo,
          code_challenge: target.challenge, code_challenge_method: 's256',
        }).toString();
        window.location.assign(authorize.toString());
        return;
      }
      const { error } = await client.auth.signInWithOAuth({
        provider,
        options: { redirectTo },
      });
      if (error) throw error;
    },
  };
}
