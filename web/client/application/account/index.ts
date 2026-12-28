import { loadClient } from '../../bindings/runtime';
import { availableProviders, openCloudAccount } from '../../cloud_access/account';
import { getOAuthCallbackUrl } from '@/lib/auth-urls';
import { delegatedCallbackUrl, expiredSignInMessage } from './delegated-client';
import { loginDestination } from './destination';
import {
  DESKTOP_ATTEMPT_TTL_MS, isDelegatedIntent, oauthCallbackUrl, readLoginIntent,
  type LoginIntent, type SignInProvider,
} from './login-intent';

export type { AccountSession } from '../../cloud_access/account';
export type { SignInProvider, LoginIntent } from './login-intent';
export type Account = Awaited<ReturnType<typeof openAccount>>;

function target(intent: LoginIntent) {
  if (!isDelegatedIntent(intent)) {
    return {
      kind: intent.kind,
      destination: (initialize: () => Promise<Response>) => loginDestination(intent.next, initialize),
    };
  }
  return {
    kind: intent.kind, state: intent.state, challenge: intent.challenge,
    callback: () => delegatedCallbackUrl(intent.kind, intent.callbackUrl),
    attemptTTL: DESKTOP_ATTEMPT_TTL_MS, expired: expiredSignInMessage(intent.kind),
  };
}

/** Application owns login policy and navigation. An SDK session can only be
 * consumed by its browser adapter, including delegated Desktop/website logins. */
export async function openAccount(location: URL, storage: Storage) {
  try {
    await loadClient();
  } catch (cause) {
    throw new Error('PuppyOne could not load. Reload the page to try again.', { cause });
  }
  const intent = readLoginIntent(location);
  const { beginOAuth, ...actions } = openCloudAccount(storage, target(intent));
  let enabled: SignInProvider[] = ['email'];
  let discovery: Promise<SignInProvider[]> | undefined;

  async function discover() {
    if (location.pathname === '/login' && process.env.NEXT_PUBLIC_AUTH_EMAIL_ONLY !== 'true') {
      try {
        enabled = ['email', ...await availableProviders()];
      } catch {
        // Optional OAuth discovery must not block the email form.
      }
    }
    return enabled.slice();
  }

  return {
    ...actions,
    intent: { ...intent },
    async initialize() { return enabled.slice(); },
    discoverProviders() { return discovery ??= discover(); },
    async signInWithProvider(provider: 'google' | 'github') {
      if (!enabled.includes(provider))
        throw new Error('This sign-in method is unavailable in this environment.');
      await beginOAuth(provider, oauthCallbackUrl(getOAuthCallbackUrl(), intent));
    },
  };
}
