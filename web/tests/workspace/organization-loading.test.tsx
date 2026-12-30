import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { SWRConfig } from 'swr';
import { beforeEach, expect, it, vi } from 'vitest';
import { OrganizationProvider, useOrganization, useRouteOrganization } from '@/contexts/OrganizationContext';
import { getOrganizations, getMembers, type OrganizationInfo } from '@/client/application/projects/organizations';

const auth = vi.hoisted(() => ({ session: {}, userId: 'alice', isAuthReady: true }));
vi.mock('@/contexts/AccountProvider', () => ({ useAuth: () => auth }));
vi.mock('@/client/application/projects/organizations', () => ({ getOrganizations: vi.fn(), getMembers: vi.fn() }));

function wrapper() {
  const cache = new Map();
  return function Test({ children }: { children: ReactNode }) {
    return <SWRConfig value={{ provider: () => cache, shouldRetryOnError: false }}><OrganizationProvider>{children}</OrganizationProvider></SWRConfig>;
  };
}
beforeEach(() => { localStorage.clear(); auth.userId = 'alice'; vi.mocked(getOrganizations).mockReset(); vi.mocked(getMembers).mockReset().mockResolvedValue([]); });

it('keeps identity loading explicit and selects a valid org without loading its members', async () => {
  let resolve!: (orgs: OrganizationInfo[]) => void;
  vi.mocked(getOrganizations).mockReturnValue(new Promise(done => { resolve = done; }));
  localStorage.setItem('puppyone_current_org:alice', 'revoked-org');
  const hook = renderHook(() => useOrganization(), { wrapper: wrapper() });
  expect(hook.result.current.isLoading).toBe(true);
  expect(hook.result.current.currentOrg).toBeNull();
  await act(async () => resolve([{ id: 'allowed' } as OrganizationInfo]));
  expect(hook.result.current.currentOrg?.id).toBe('allowed');
  expect(hook.result.current.isLoading).toBe(false);
  expect(getMembers).not.toHaveBeenCalled();
});

it('fetches members only for the consumer that explicitly needs them', async () => {
  vi.mocked(getOrganizations).mockResolvedValue([{ id: 'org' } as OrganizationInfo]);
  const hook = renderHook(({ includeMembers }) => useOrganization({ includeMembers }), { wrapper: wrapper(), initialProps: { includeMembers: false } });
  await waitFor(() => expect(hook.result.current.currentOrg?.id).toBe('org'));
  expect(getMembers).not.toHaveBeenCalled();
  hook.rerender({ includeMembers: true });
  await waitFor(() => expect(getMembers).toHaveBeenCalledExactlyOnceWith('org'));
});

it('does not reuse another signed-in user’s organization snapshot', async () => {
  vi.mocked(getOrganizations).mockResolvedValueOnce([{ id: 'alice-org' } as OrganizationInfo]).mockImplementation(() => new Promise(() => {}));
  const hook = renderHook(() => useOrganization(), { wrapper: wrapper() });
  await waitFor(() => expect(hook.result.current.currentOrg?.id).toBe('alice-org'));
  auth.userId = 'bob';
  hook.rerender();
  expect(hook.result.current.currentOrg).toBeNull();
  expect(hook.result.current.isLoading).toBe(true);
});

it('restores an empty read-only membership and forgets it after revocation', async () => {
  const a = { id: 'a', is_default: true } as OrganizationInfo;
  const b = { id: 'b', role: 'viewer', can_create_projects: false } as OrganizationInfo;
  vi.mocked(getOrganizations).mockResolvedValue([b, a]);
  const first = renderHook(() => useOrganization(), { wrapper: wrapper() });
  await waitFor(() => expect(first.result.current.currentOrg?.id).toBe('a'));
  act(() => first.result.current.switchOrg('b'));
  act(() => first.result.current.switchOrg('not-a-member'));
  expect(first.result.current.currentOrg?.id).toBe('b');
  first.unmount();
  const next = renderHook(() => useOrganization(), { wrapper: wrapper() });
  await waitFor(() => expect(next.result.current.currentOrg?.id).toBe('b'));
  vi.mocked(getOrganizations).mockResolvedValue([a]);
  await act(() => next.result.current.refreshOrgs());
  expect(next.result.current.currentOrg?.id).toBe('a');
  vi.mocked(getOrganizations).mockResolvedValue([b, a]);
  await act(() => next.result.current.refreshOrgs());
  expect(next.result.current.currentOrg?.id).toBe('a');
});

it('reveals only an explicit switch and cancels the old frame on fast switches', async () => {
  const effects = await import('@/features/workspace/organizationReveal');
  const stop = vi.fn();
  const reveal = vi.spyOn(effects, 'revealOrganization').mockReturnValue(stop);
  vi.mocked(getOrganizations).mockResolvedValue([
    { id: 'pro', is_default: true }, { id: 'team' },
  ] as OrganizationInfo[]);
  const hook = renderHook(() => useOrganization(), { wrapper: wrapper() });
  await waitFor(() => expect(hook.result.current.currentOrg?.id).toBe('pro'));
  act(() => hook.result.current.switchOrg('team', 'route'));
  act(() => hook.result.current.switchOrg('team'));
  act(() => hook.result.current.switchOrg('unknown'));
  expect(reveal).not.toHaveBeenCalled();
  act(() => hook.result.current.switchOrg('pro'));
  expect(reveal).toHaveBeenCalledTimes(1);
  act(() => hook.result.current.switchOrg('team'));
  expect(stop).toHaveBeenCalledTimes(1);
  expect(reveal).toHaveBeenCalledTimes(2);
  hook.unmount();
  expect(stop).toHaveBeenCalledTimes(2);
});

it('does not let the departing cloud project switch the user back during navigation', async () => {
  vi.mocked(getOrganizations).mockResolvedValue([
    { id: 'pro', is_default: true }, { id: 'team' },
  ] as OrganizationInfo[]);
  const hook = renderHook((project: string) => {
    const organization = useOrganization();
    useRouteOrganization(project, project ? 'team' : null, organization);
    return organization;
  }, { wrapper: wrapper(), initialProps: 'project-team' });
  await waitFor(() => expect(hook.result.current.currentOrg?.id).toBe('team'));
  act(() => hook.result.current.switchOrg('pro'));
  expect(hook.result.current.currentOrg?.id).toBe('pro');
  hook.rerender('');
  hook.rerender('project-team');
  expect(hook.result.current.currentOrg?.id).toBe('team');
});
