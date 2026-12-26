/** One portable client per browser realm. No token or login lives here.
 * A failed load can be retried, but never substitutes a second network path. */
export type Client = typeof import('@/packages/client-wasm/client_core');
let ready: Client | undefined;
let pending: Promise<Client> | undefined;

export function loadedClient() {
  return ready;
}

export function loadClient(): Promise<Client> {
  if (ready) return Promise.resolve(ready);
  pending ??= import('@/packages/client-wasm/client_core').then(async bindings => {
    await bindings.default();
    return ready = bindings;
  }).catch(cause => {
    pending = undefined;
    throw new Error('client_unavailable', { cause });
  });
  return pending;
}
