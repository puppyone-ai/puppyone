import { StrictMode } from 'react';
import { act, fireEvent, render } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import HomePage from '@/app/(main)/projects/[projectId]/home/page';

// Supply only the route parameter normally unwrapped by Next.
vi.mock('react', async original => ({
  ...await original<typeof import('react')>(),
  use: () => ({ projectId: 'project' }),
}));

const { historyRead, request, push } = vi.hoisted(() => ({
  historyRead: vi.fn(async () => ({ commits: [] })),
  request: vi.fn(async () => ({
    project: { id: 'project', name: 'Sample' }, nodes: { total: 0 }, resources: [],
  })),
  push: vi.fn(),
}));
const session = { revision: 1 };
vi.mock('@/contexts/AccountProvider', () => ({
  useAuth: () => ({ userId: 'u', session, isAuthReady: true }),
}));
vi.mock('@/contexts/workspace/session', () => ({ useProjectSession: () => vi.fn() }));
vi.mock('@/contexts/workspace/navigation', () => ({ useWorkspaceRouter: () => ({ push }) }));
vi.mock('@/contexts/OnboardingContext.tsx', () => ({ useOnboarding: () => ({ completeStep: vi.fn() }) }));
vi.mock('@/client/application/projects/resources', () => ({ dashboardResourceKey: vi.fn() }));
vi.mock('@/client/application/projects/dashboard', () => ({ getResourceDashboard: request }));
vi.mock('@/client/application/repository/published', () => ({
  treeList: async () => [], getProjectHistory: historyRead, sortNodes: (v: unknown) => v,
}));
vi.mock('@/components/loading', () => ({ ProjectPageLoadingShell: () => null }));
vi.mock('@/components/ProjectGitHealthBadge', () => ({ ProjectGitHealthBadge: () => null }));
vi.mock('@/components/ui/CountBadge', () => ({ CountBadge: () => null }));
vi.mock('@/app/(main)/projects/[projectId]/home/components/TreeRows', () => ({ TreeRows: () => null }));
vi.mock('@/app/(main)/projects/[projectId]/home/components/GetStartedPanel', () => ({ GetStartedPanel: () => null }));
vi.mock('@/app/(main)/projects/[projectId]/home/components/ApChip', () => ({ ApChip: () => null }));

it('leaves history closed and refreshes the dashboard only on a later revision', async () => {
  const params = Promise.resolve({ projectId: 'project' });
  const view = () => (
    <StrictMode><SWRGlobalProvider><HomePage params={params} /></SWRGlobalProvider></StrictMode>
  );
  const page = render(view());
  await act(async () => { page.rerender(view()); });
  expect(request).toHaveBeenCalledTimes(1);
  session.revision += 1;
  await act(async () => { page.rerender(view()); });
  expect(request).toHaveBeenCalledTimes(2);
  expect(historyRead).not.toHaveBeenCalled();
  fireEvent.click(page.getByRole('button', { name: 'View history' }));
  expect(push).toHaveBeenCalledWith('/projects/project/changes');
});
