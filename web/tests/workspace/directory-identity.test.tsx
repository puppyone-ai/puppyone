import { QueryOwner } from '@/lib/hooks/queryOwner';
import { useProjects } from '@/lib/hooks/useData';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import { OrganizationProvider, useOrganization } from '@/contexts/OrganizationContext';
import { SWRConfig } from 'swr';
import { vi, it, expect } from 'vitest';
import { render, waitFor, screen } from '@testing-library/react';

const state = vi.hoisted(() => ({ id: 'alpha', load: vi.fn(), orgs: vi.fn() }));
vi.mock('@/contexts/AccountProvider', () => ({
  useAuth: () => ({ userId: state.id, isAuthReady: true, session: { user: { id: state.id } } }),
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
