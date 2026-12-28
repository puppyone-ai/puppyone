import { afterEach, expect, it, vi } from 'vitest';
import { openAccount } from '@/client/application/account';
import { AgentClient } from '@/client/application/agent/client';
import { refreshDeployment } from '@/client/application/deployment';
import { listDir } from '@/client/application/repository/published';

const blocked = vi.hoisted(() => ({ sdk: vi.fn(), load: vi.fn() }));
vi.mock('@supabase/ssr', () => ({ createBrowserClient: blocked.sdk }));
vi.mock('@/client/bindings/runtime', () => ({
  loadedClient: () => undefined,
  loadClient: blocked.load,
}));

afterEach(() => vi.unstubAllGlobals());

it('does not fall back to the SDK or a second request path when the shared client fails to load', async () => {
  const http = vi.fn();
  vi.stubGlobal('fetch', http);
  blocked.load.mockRejectedValue(new Error('client_unavailable'));
  await expect(openAccount(new URL('https://app.invalid/login'), sessionStorage)).rejects.toThrow('Reload the page');
  await expect(refreshDeployment()).rejects.toThrow('client_unavailable');
  await expect(listDir('project')).rejects.toThrow('client_unavailable');
  await expect(new AgentClient('p').snapshot('run')).rejects.toThrow('client_unavailable');
  expect(blocked.sdk).not.toHaveBeenCalled();
  expect(http).not.toHaveBeenCalled();
});
