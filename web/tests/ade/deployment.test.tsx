import { act, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { SWRConfig } from 'swr';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import { GET } from '@/app/api/deployment/route';
import { DeploymentFeature, DeploymentProvider } from '@/contexts/Deployment';
import { getServerDeployment } from '@/lib/server-deployment';
import { refreshDeployment } from '@/client/application/deployment';

const config = {
  schemaVersion: 1, capabilities: {
    personalComputers: true, cloudComputers: true, cloudScreen: false, isolatedAgents: false,
    billing: false, inference: 'operator', screenRelay: true,
  },
};
const api = 'https://qubits-api.puppyone.ai';

function backend(base: string, status: number, document: unknown = null) {
  vi.stubEnv('API_INTERNAL_URL', base);
  const request = vi.fn(async () => Response.json(document, { status }));
  vi.stubGlobal('fetch', request);
  return request;
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

it('only exposes Rust-projected public features from the configured API, never a redirect target', async () => {
  const request = backend('http://api:9090/api/v1', 200, {
    ...config, apiBase: api, source: 'legacy', capabilities: { ...config.capabilities, token: 'ignore' },
  });
  expect(await getServerDeployment()).toEqual({ ...config, source: 'published', directories: 'both', refreshAfterMs: 300_000 });
  expect(request).toHaveBeenCalledWith(new URL('http://api:9090/.well-known/puppyone'), expect.objectContaining({
    credentials: 'omit', redirect: 'error', cache: 'no-store',
  }));
  request.mockRejectedValue(new Error('offline'));
  expect(await getServerDeployment()).toBeNull();
});

it.each([api, 'https://api.puppyone.ai/api/v1/'])('supports pre-discovery %s only on 404', async base => {
  backend(base, 404);
  const response = await GET();
  expect(response.status).toBe(200);
  expect(response.headers.get('cache-control')).toBe('no-store');
  const snapshot = await response.json();
  expect(snapshot).toMatchObject({ source: 'legacy', directories: 'both' });
  const request = backend('https://unused.invalid', 200, snapshot);
  expect(await refreshDeployment()).toEqual(snapshot);
  expect(request).toHaveBeenCalledWith('/api/deployment', expect.objectContaining({ credentials: 'omit' }));
  const restricted = { ...snapshot, source: 'published', capabilities: config.capabilities };
  await expect(refreshDeployment(restricted)).rejects.toThrow('unavailable');
});

it.each([
  ['https://self-hosted.example', 404], ['https://qubits-api.puppyone.ai.example', 404],
  ['http://api.puppyone.ai', 404], [api, 301], [api, 429], [api, 503], [api, 200],
] as const)('does not infer support from %s returning %s', async (base, status) => {
  vi.stubEnv('NEXT_PUBLIC_API_URL', api);
  backend(base, status, { schemaVersion: 2, capabilities: config.capabilities });
  const response = await GET();
  expect(response.status).toBe(503);
  expect(await response.json()).toEqual({ schemaVersion: 1, capabilities: null });
});

it('accepts early schema 1 and rejects invalid switches and unknown versions', async () => {
  const caps = { ...config.capabilities, cloudScreen: undefined, isolatedAgents: undefined };
  backend(api, 200, { ...config, capabilities: caps });
  expect((await getServerDeployment())?.capabilities.cloudScreen).toBe(true);
  backend(api, 200, { ...config, capabilities: { ...caps, cloudComputers: false } });
  expect(await getServerDeployment()).toMatchObject({
    directories: 'personal', capabilities: { cloudScreen: false, isolatedAgents: false },
  });
  backend(api, 200, { ...config, schemaVersion: 3 });
  expect(await getServerDeployment()).toBeNull();
  backend(api, 200, { ...config, capabilities: { ...caps, billing: 'false' } });
  expect(await getServerDeployment()).toBeNull();
  await expect(refreshDeployment()).rejects.toThrow('unavailable');
});

it('keeps cloud creation and personal screen available in a headless deployment', async () => {
  backend(api, 200, config);
  render(<DeploymentProvider initial={await getServerDeployment()}>
    <DeploymentFeature name="cloudComputers">new computer</DeploymentFeature>
    <DeploymentFeature name="cloudScreen">cloud desktop</DeploymentFeature>
    <DeploymentFeature name="screenRelay">personal relay</DeploymentFeature>
    <DeploymentFeature name="billing">pay</DeploymentFeature>
  </DeploymentProvider>);
  expect(screen.queryByText('cloud desktop')).toBeNull();
  expect(screen.queryByText('pay')).toBeNull();
  expect(document.body.textContent).toContain('new computer');
  expect(document.body.textContent).toContain('personal relay');
});

it('rechecks the initial legacy snapshot without waiting for a tab switch, then slows to the published-policy interval', async () => {
  vi.useFakeTimers();
  backend(api, 404);
  const initial = await getServerDeployment();
  const request = backend(api, 200, config);
  render(<SWRConfig value={{ provider: () => new Map() }}>
    <DeploymentProvider initial={initial}>
      <DeploymentFeature name="cloudScreen">cloud desktop</DeploymentFeature>
    </DeploymentProvider>
  </SWRConfig>);
  expect(screen.queryByText('cloud desktop')).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.queryByText('cloud desktop')).toBeNull();
  await act(async () => { await vi.advanceTimersByTimeAsync(120_000); });
  expect(request).toHaveBeenCalledTimes(1);
});

it('recovers on a still-open page after an outage outlasting the global retry limit', async () => {
  vi.useFakeTimers();
  const request = backend(api, 200, config);
  for (let i = 0; i < 4; i++) request.mockResolvedValueOnce(Response.json({}, { status: 503 }));
  render(<SWRConfig value={{ provider: () => new Map() }}>
    <SWRGlobalProvider>
      <DeploymentProvider initial={null}>
        <DeploymentFeature name="personalComputers">personal directory</DeploymentFeature>
      </DeploymentProvider>
    </SWRGlobalProvider>
  </SWRConfig>);
  await act(async () => { await vi.advanceTimersByTimeAsync(500); });
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.queryByText('personal directory')).toBeNull();
  await act(async () => { await vi.advanceTimersByTimeAsync(180_000); });
  expect(request).toHaveBeenCalledTimes(5);
  expect(screen.queryByText('personal directory')).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(180_000); });
  expect(request).toHaveBeenCalledTimes(5);
});

it('pauses deployment retry in the background and stops the timer on unmount', async () => {
  vi.useFakeTimers();
  let visible = true;
  const request = backend(api, 503);
  const view = render(<SWRConfig value={{ provider: () => new Map(), isVisible: () => visible }}>
    <DeploymentProvider initial={null}>
      <DeploymentFeature name="personalComputers">personal directory</DeploymentFeature>
    </DeploymentProvider>
  </SWRConfig>);
  await act(async () => { await vi.advanceTimersByTimeAsync(500); });
  expect(request).toHaveBeenCalledTimes(1);
  visible = false;
  await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
  expect(request).toHaveBeenCalledTimes(1);
  visible = true;
  await act(async () => { await vi.advanceTimersByTimeAsync(5_000); });
  expect(request).toHaveBeenCalledTimes(2);
  view.unmount();
  await act(async () => { await vi.advanceTimersByTimeAsync(180_000); });
  expect(request).toHaveBeenCalledTimes(2);
});

it('keeps unscoped and pending views closed', () => {
  render(<DeploymentFeature name="personalComputers">personal directory</DeploymentFeature>);
  expect(screen.queryByText('personal directory')).toBeNull();
});

it('limits public metadata bytes like the native adapter', async () => {
  backend(api, 200, { ...config, padding: 'x'.repeat(16 * 1024) });
  expect(await getServerDeployment()).toBeNull();
});

it.each([401, 403, 410])('withdraws on %s and cannot re-open through the legacy fallback', async status => {
  backend(api, 200, config);
  const previous = await getServerDeployment();
  backend(api, status);
  const response = await GET();
  expect(response.status).toBe(403);
  const rejection = await response.json();
  expect(rejection).toMatchObject({ source: 'denied', directories: 'disabled' });
  backend(api, status);
  const denied = await refreshDeployment(previous);
  expect(denied).toEqual(rejection);
  backend(api, 404);
  const legacy = await getServerDeployment();
  backend(api, 200, legacy);
  await expect(refreshDeployment(denied)).rejects.toThrow('unavailable');
  backend(api, 200, config);
  expect(await refreshDeployment(denied)).toEqual(previous);
});
