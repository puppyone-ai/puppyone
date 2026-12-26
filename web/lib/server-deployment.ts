import { getServerApiBaseUrl } from './server-env';
import { readDeployment } from './deployment';

export async function getServerDeployment() {
  try {
    // Only the configured backend, no incoming cookies, headers or credential forwarding.
    const endpoint = new URL('/.well-known/puppyone', getServerApiBaseUrl());
    const result = await fetch(endpoint, {
      cache: 'no-store', credentials: 'omit', redirect: 'error', signal: AbortSignal.timeout(3000),
    });
    if (!result.ok) return null;
    return readDeployment(await result.json());
  } catch {
    return null;
  }
}
