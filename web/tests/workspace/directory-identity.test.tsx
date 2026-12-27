import { AccountQueries } from '@/contexts/AccountQueries';
import { QueryOwner } from '@/lib/hooks/queryOwner';
import { useProjects } from '@/lib/hooks/useData';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import { OrganizationProvider, useOrganization } from '@/contexts/OrganizationContext';
import { SWRConfig } from 'swr';
import { vi, it, expect } from 'vitest';
import { act, render, waitFor, screen } from '@testing-library/react';

const state = vi.hoisted(() => ({ id: 'alpha', intent: 'web', load: vi.fn(), orgs: vi.fn() }));
vi.mock('@/contexts/AccountProvider', () => ({
  useAuth: () => ({ userId: state.id, loginIntent: { kind: state.intent }, isAuthReady: true, session: { user: { id: state.id } } }),
}));
vi.mock('@/client/application/projects/organizations', () => ({ getOrganizations: state.orgs }));
vi.mock('@/client/application/projects/catalog', () => ({ getProjects: state.load }));

function List({ keyed }: { keyed: boolean }) {
  const { currentOrg } = useOrganization();
  const data = useProjects(currentOrg?.id ?? null, keyed ? state.id : undefined);
  return <div data-testid="inventory">{currentOrg?.id ?? '…'}|{data.projects.map(p => p.id).join(',')}</div>;
}
// Preserve the document's SWR cache, remount the org context as MainLayout does.
function View({ keyed }: { keyed: boolean }) {
  return <SWRConfig value={{ provider: () => new Map() }}><SWRGlobalProvider>
    <QueryOwner.Provider value={state.id}>
      <OrganizationProvider key={state.id}><List keyed={keyed} /></OrganizationProvider>
    </QueryOwner.Provider>
  </SWRGlobalProvider></SWRConfig>;
}

it.each([true, false])('the previous list should be absent across a same-org account change, keyed = %s', async keyed => {
  state.id = 'alpha';
  state.orgs.mockReset().mockImplementation(async () => [{ id: 'same-org', name: 'Team' }]);
  state.load.mockReset().mockResolvedValueOnce([{ id: 'first-list', org_id: 'same-org' }])
    .mockReturnValueOnce(new Promise(() => {}));
  const view = render(<View keyed={keyed} />);
  const shown = () => screen.getByTestId('inventory').textContent;
  await waitFor(() => expect(shown()).toBe('same-org|first-list'));
  state.id = 'beta';
  view.rerender(<View keyed={keyed} />);
  await waitFor(() => expect(state.orgs).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(shown()?.startsWith('same-org|')).toBe(true));
  expect(shown()).toBe('same-org|');
  expect(state.load).toHaveBeenCalledTimes(2);
});

it('keeps the catalog closed when the selected account is missing or belongs to an earlier render', async () => {
  state.load.mockReset();
  state.id = 'beta';
  state.orgs.mockResolvedValue([{ id: 'same-org', name: 'Team' }]);
  function Disabled() {
    const missing = useProjects('same-org', null);
    const different = useProjects('same-org', 'alpha');
    return <div>{missing.status}/{different.status}</div>;
  }
  render(<QueryOwner.Provider value={state.id}><Disabled /></QueryOwner.Provider>);
  expect(screen.getByText('idle/idle')).toBeTruthy();
  expect(state.load).not.toHaveBeenCalled();
});

it('binds queries at the account root independently of the task UI and isolates delegated logins', async () => {
  state.id = 'one';
  state.load.mockReset().mockResolvedValueOnce([{ id: 'first' }]).mockResolvedValueOnce([{ id: 'second' }]);
  function Consumer() {
    const { projects } = useProjects('org');
    return <span data-testid="rows">{projects.map(row => row.id).join(',')}</span>;
  }
  const tree = () => <AccountQueries><Consumer /></AccountQueries>;
  const rows = () => screen.getByTestId('rows').textContent;
  const view = render(tree());
  try {
    await waitFor(() => expect(rows()).toBe('first'));
    for (const intent of ['desktop', 'website']) {
      state.intent = intent;
      state.id = 'temporary';
      view.rerender(tree());
      expect(rows()).toBe('');
      expect(state.load).toHaveBeenCalledTimes(1);
    }
    state.intent = 'web';
    state.id = 'two';
    view.rerender(tree());
    expect(rows()).toBe('');
    await waitFor(() => expect(rows()).toBe('second'));
    expect(state.load).toHaveBeenCalledTimes(2);
  } finally {
    state.intent = 'web';
  }
});

it.each(['removed', 'denied'])('requires a fresh catalog after membership was %s and restored', async reason => {
  const allowed = [{ id: 'team', name: 'Team' }];
  state.id = 'member';
  state.orgs.mockReset().mockResolvedValue(allowed);
  state.load.mockReset().mockResolvedValueOnce([{ id: 'old', org_id: 'team' }])
    .mockRejectedValueOnce(Object.assign(new Error('Unavailable'), { status: 503 }))
    .mockResolvedValueOnce([{ id: 'new', org_id: 'team' }]);
  let retry!: () => Promise<void>;
  let refresh!: () => Promise<unknown>;
  function Catalog() {
    const { currentOrg, refreshOrgs } = useOrganization();
    const { projects, status, refresh: refreshProjects } = useProjects(currentOrg?.id);
    retry = refreshOrgs;
    refresh = refreshProjects;
    return <span data-testid="result">{currentOrg?.id}:{status}:{projects.map(p => p.id).join(',')}</span>;
  }
  render(<AccountQueries><OrganizationProvider><Catalog /></OrganizationProvider></AccountQueries>);
  const result = () => screen.getByTestId('result').textContent;
  await waitFor(() => expect(result()).toBe('team:ready:old'));
  if (reason === 'denied') state.orgs.mockRejectedValueOnce(Object.assign(new Error('Denied'), { status: 403 }));
  else state.orgs.mockResolvedValueOnce([]);
  await act(async () => { await retry(); });
  expect(result()).toBe(':idle:');
  await act(async () => { await retry(); });
  await waitFor(() => expect(result()).toBe('team:error:'));
  await act(async () => { await refresh(); });
  expect(result()).toBe('team:ready:new');
});
