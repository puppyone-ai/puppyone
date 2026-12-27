import { loadClient } from '../../bindings/runtime';
import { createBrowserLogin } from '../../browser/account/login';

export type { AccountSession } from '../../browser/account/login';
export type { SignInProvider, LoginIntent } from './login-intent';

export type Account = ReturnType<typeof createBrowserLogin>;

/** Resolve the portable client before creating an SDK instance. Expose only
 * product actions and a profile. The delegated login never owns Web requests. */
export async function openAccount(location: URL, storage: Storage): Promise<Account> {
  try {
    await loadClient();
  } catch (cause) {
    throw new Error('PuppyOne could not load. Reload the page to try again.', { cause });
  }
  return createBrowserLogin(location, storage);
}
