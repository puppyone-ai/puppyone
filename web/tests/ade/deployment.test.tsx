import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { DeploymentFeature, DeploymentProvider } from '@/contexts/Deployment';
import { readDeployment } from '@/lib/deployment';
import { getServerDeployment } from '@/lib/server-deployment';

const config = {
  schemaVersion: 1, capabilities: {
    personalComputers: true, cloudComputers: true, cloudScreen: false, isolatedAgents: false,
    billing: false, inference: 'operator', screenRelay: true,
  },
};

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

it('projects only public features from the configured API, never a redirect target', async () => {
  vi.stubEnv('API_INTERNAL_URL', 'http://api:9090/api/v1');
  const request = vi.fn().mockResolvedValue({ ok: true, json: async () => ({
    ...config, apiBase: 'https://other.invalid', capabilities: { ...config.capabilities, token: 'ignore' },
  }) });
  vi.stubGlobal('fetch', request);
  expect(await getServerDeployment()).toEqual(config.capabilities);
  expect(request.mock.calls[0][0].href).toBe('http://api:9090/.well-known/puppyone');
  expect(request.mock.calls[0][1]).toMatchObject({ credentials: 'omit', redirect: 'error', cache: 'no-store' });
  request.mockRejectedValue(new Error('offline'));
  expect(await getServerDeployment()).toBeNull();
});

it('accepts older schema 1 clients and rejects malformed capability documents', () => {
  const caps = { ...config.capabilities, cloudScreen: undefined, isolatedAgents: undefined };
  expect(readDeployment({ ...config, capabilities: caps })?.cloudScreen).toBe(true);
  expect(readDeployment({ ...config, capabilities: { ...caps, cloudComputers: false } })?.cloudScreen).toBe(false);
  expect(readDeployment({ ...config, schemaVersion: 3 })).toBeNull();
  expect(readDeployment({ ...config, capabilities: { ...caps, billing: 'false' } })).toBeNull();
});

it('keeps cloud creation and personal screen available in a headless deployment', () => {
  render(<DeploymentProvider initial={readDeployment(config)}>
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
