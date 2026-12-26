import { createDelegatedContext } from './delegatedContext';
import type { Session } from '@supabase/supabase-js';
import { attachWebAccount, initialAccount, watchAccount } from '../credentials';
import { accountActions } from './actions';
import { readyPlan } from '../../bindings/operations';
import { admitAccount } from '../../bindings/account';
import { apiDestination } from '../http';
import { getOAuthCallbackUrl } from '@/lib/auth-urls';
import { authEvent } from '@/client/application/account/auth-errors';
import { createLoginCoordinator } from './completion';
import { isDelegatedIntent, oauthCallbackUrl, readLoginIntent, type SignInProvider } from '@/client/application/account/login-intent';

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

export function createBrowserLogin(location: URL, storage: Storage) {
  const url = process.env.NEXT_PUBLIC_SUPABASE_URL;
  const key = process.env.NEXT_PUBLIC_SUPABASE_ANON_KEY;
  if (!url || !key) throw new Error('Supabase is not configured');
  const intent = readLoginIntent(location);
  const temporary = isDelegatedIntent(intent)
    ? createDelegatedContext({ client: intent.kind, url, key, state: intent.state, storage })
    : null;
  const client = temporary?.client ?? attachWebAccount(url, key);
  const coordinator = createLoginCoordinator({
    client,
    intent,
    clear: temporary?.clear,
  });
  let enabled: SignInProvider[] = ['email'];
  let initialization: Promise<SignInProvider[]> | null = null;
  let providerDiscovery: Promise<SignInProvider[]> | null = null;
  return {
    intent,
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
    initialize(): Promise<SignInProvider[]> {
      initialization ??= initialize();
      return initialization;
    },
    discoverProviders(): Promise<SignInProvider[]> {
      providerDiscovery ??= discoverProviders();
      return providerDiscovery;
    },
    async signInWithProvider(provider: 'google' | 'github') {
      if (!enabled.includes(provider))
        throw new Error('This sign-in method is unavailable in this environment.');
      admitAccount('account.beginOAuth');
      authEvent('login_started', intent.kind, provider);
      if (isDelegatedIntent(intent)) {
        // The delegated client owns the verifier; authorize with its challenge.
        const authorize = new URL('/auth/v1/authorize', url);
        authorize.search = new URLSearchParams({ provider,
          redirect_to: oauthCallbackUrl(getOAuthCallbackUrl(), intent),
          code_challenge: intent.challenge, code_challenge_method: 's256',
        }).toString();
        window.location.assign(authorize.toString());
        return;
      }
      const { error } = await client.auth.signInWithOAuth({
        provider,
        options: { redirectTo: oauthCallbackUrl(getOAuthCallbackUrl(), intent) },
      });
      if (error) throw error;
    },
  };
  async function initialize(): Promise<SignInProvider[]> {
    // Email is the baseline sign-in path and never waits on the network.
    return enabled;
  }

  async function discoverProviders(): Promise<SignInProvider[]> {
    // Optional OAuth buttons are discovered after the form is usable, so a slow
    // or failing capability probe cannot block email sign-in.
    if (location.pathname !== '/login' || process.env.NEXT_PUBLIC_AUTH_EMAIL_ONLY === 'true')
      return enabled;
    try {
      const plan = readyPlan(['account.methods'], 'public');
      const response = await fetch(apiDestination(plan.endpoint), {
        method: plan.method, cache: 'no-store', credentials: 'omit', redirect: 'error',
        signal: AbortSignal.timeout(10_000),
      });
      if (response.ok) {
        const providers = (await response.json())?.data?.providers;
        if (Array.isArray(providers))
          enabled = ['email', ...(['google', 'github'] as const).filter(name => providers.includes(name))];
      }
    } catch {
      // Advisory only: the actual sign-in request reports real failures.
    }
    return enabled;
  }
}
