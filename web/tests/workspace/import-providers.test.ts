import { expect, it, vi } from 'vitest';
import { listImportProviders } from '@/client/application/imports/jobs';
import { loadedClient } from '@/client/bindings/runtime';
import { apiRequest } from '@/client/browser/http';
import requests from '@/packages/client-wasm/requests.json';

vi.mock('@/client/browser/http', () => ({ apiRequest: vi.fn() }));

it('discovers one-time imports through the deployed provider contract', async () => {
  const providers = [{ provider: 'url', display_name: 'Web page', icon: null }];
  vi.mocked(apiRequest).mockResolvedValueOnce(providers);
  await expect(listImportProviders()).resolves.toEqual(providers);
  expect(apiRequest).toHaveBeenCalledExactlyOnceWith('/api/v1/imports/providers', { replaySession: true });
});

it('cannot emit a retired route, even under another operation name', () => {
  for (const [, path] of Object.values(requests.cloud)) {
    expect(path).not.toMatch(/\/(?:sandbox-endpoints|synchronize|conflicts)(?:\/|$)/);
  }
});

it.each(['sync.status', 'sync.bootstrap', 'github.connect', 'sandbox.list', 'sandbox.create',
  'published.conflict', 'published.conflicts', 'published.resolve'])(
  'rejects retired operation %s at the WASM boundary', name => {
    expect(() => loadedClient()!.plan_operation(name, '[]', '')).toThrow();
  },
);

it('preserves old workflow bookmarks without sending a binding request', async () => {
  const redirect = vi.fn();
  vi.doMock('next/navigation', () => ({ redirect }));
  try {
    const { default: WorkflowsPage } = await import('@/app/(main)/projects/[projectId]/workflows/page');
    await WorkflowsPage({ params: Promise.resolve({ projectId: 'team/a#b' }) });
    expect(redirect).toHaveBeenCalledExactlyOnceWith('/projects/team%2Fa%23b/data');
  } finally {
    vi.doUnmock('next/navigation');
  }
});
