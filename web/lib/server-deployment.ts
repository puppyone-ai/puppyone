import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { discover_deployment, initSync } from '@/packages/client-wasm/client_core';
import type { DeploymentSnapshot } from './deployment';
import { getServerApiBaseUrl } from './server-env';

let initialized = false;

function project(base: string, status: number, body: string): DeploymentSnapshot | null {
  if (!initialized) {
    // The standalone server ships the exact module used by the browser.
    initSync({ module: readFileSync(join(process.cwd(), 'packages/client-wasm/client_core_bg.wasm')) });
    initialized = true;
  }
  const result = discover_deployment(base, status, body);
  return result ? JSON.parse(result) : null;
}

export async function getServerDeployment(phase: 'render' | 'refresh' = 'render'): Promise<DeploymentSnapshot | null> {
  try {
    // Only the configured backend. No incoming cookies, headers or credential forwarding.
    const base = getServerApiBaseUrl();
    // Keep the first paint bounded. Background discovery can tolerate a slower
    // connection without delaying the page or exhausting the browser's request budget.
    const timeout = phase === 'render' ? 3_000 : 10_000;
    const result = await fetch(new URL('/.well-known/puppyone', base), {
      cache: 'no-store', credentials: 'omit', redirect: 'error', signal: AbortSignal.timeout(timeout),
    });
    if (result.status === 200) return project(base, result.status, await result.text());
    await result.body?.cancel();
    return project(base, result.status, '');
  } catch {
    return null;
  }
}
