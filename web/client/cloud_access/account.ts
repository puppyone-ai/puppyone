import type { AccountTarget } from '../bindings/account';
import { createBrowserLogin } from '../browser/account/login';
import { initializeSignIn, signInMethods } from '../bindings/api';

export type { AccountSession } from '../browser/account/login';

/** Bind the admitted initialization operation before opening the platform SDK. */
export function openCloudAccount(storage: Storage, target: AccountTarget) {
  return createBrowserLogin(storage, target, initializeSignIn);
}

export async function availableProviders() {
  const response = await signInMethods();
  if (!response.ok) return [];
  const providers: unknown = (await response.json())?.data?.providers;
  return Array.isArray(providers)
    ? (['google', 'github'] as const).filter(name => providers.includes(name))
    : [];
}
