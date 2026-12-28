import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { SWRConfig, useSWRConfig } from 'swr';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { mockPersonalComputers, mocks } from './shellFixtures';
import { AdeWorkspaceShell } from '@/features/ade/AdeWorkspaceShell';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import { AccountQueries } from '@/contexts/AccountQueries';
import { DeploymentProvider, useDirectoryStatus } from '@/contexts/Deployment';
import { GET } from '@/app/api/deployment/route';
import { getServerDeployment } from '@/lib/server-deployment';
import * as data from '@/lib/hooks/useData';
import * as http from '@/client/browser/http';

const api = 'https://qubits-api.puppyone.ai';
const config = (personal: boolean, cloud: boolean) => ({
  schemaVersion: 1, capabilities: {
    personalComputers: personal, cloudComputers: cloud, screenRelay: false, billing: false, inference: 'native',
  },
});
const projects = vi.fn();
const hosts = () => mocks.apiRaw.mock.calls.filter(([url]) => url === '/api/v1/hosts');
const cloud = () => projects.mock.calls.filter(([url]) => url.startsWith('/api/v1/projects?'));
const sidebar = () => within(screen.getByLabelText('Agent sidebar'));

let refreshCloud: () => Promise<unknown>;
let revalidate: () => void;
function Workspace() {
  const { mutate } = useSWRConfig();
  refreshCloud = () => mutate(['projects', 'org-1', 'user-1']);
  revalidate = useDirectoryStatus().retry;
  return <AdeWorkspaceShell />;
}

beforeEach(async () => {
  mockPersonalComputers();
  // Use the actual SWR keys, Application, Cloud Access, WASM and renderer.
  // Only the two directory transports and signed-in identity are fixtures.
  const actual = await vi.importActual<typeof data>('@/lib/hooks/useData');
  vi.spyOn(data, 'useProjects').mockImplementation(actual.useProjects);
  vi.spyOn(http, 'apiRequest').mockImplementation(projects.mockResolvedValue(mocks.projects));
  vi.stubEnv('API_INTERNAL_URL', api);
});

afterEach(() => {
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

async function launch(status: number, document?: unknown) {
  const upstream = vi.fn(async () => Response.json(document ?? {}, { status }));
  vi.stubGlobal('fetch', (url: URL | string) => {
    if (url === '/api/deployment') return GET();
    if (String(url) === api + '/.well-known/puppyone') return upstream();
    throw new Error('Unexpected transport');
  });
  const initial = await getServerDeployment();
  render(<SWRConfig value={{ provider: () => new Map(), shouldRetryOnError: false, dedupingInterval: 0 }}>
    <DeploymentProvider initial={initial}><AccountQueries><Workspace /></AccountQueries></DeploymentProvider>
  </SWRConfig>);
  return upstream;
}

it('loads Windows, an offline Mac and a Cloud Computer when bundled discovery returns 404', async () => {
  await launch(404);
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  expect(sidebar().getByRole('tab', { name: /Mac.*Offline/ })).toBeTruthy();
  expect(sidebar().getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
  expect(hosts()).toHaveLength(1);
  expect(cloud()).toHaveLength(1);
});

it('never calls a failed deployment empty, even with a remembered device, and retries in place', async () => {
  localStorage.setItem('puppyone.ade.computer.user-1', 'device:a0000000-0000-4000-8000-000000000001');
  const upstream = await launch(503);
  await screen.findByText(/check which computers/);
  expect(sidebar().queryByText('No computers here yet.')).toBeNull();
  expect(hosts()).toHaveLength(0);
  expect(cloud()).toHaveLength(0);
  upstream.mockImplementation(async () => Response.json(config(true, true)));
  fireEvent.click(sidebar().getByRole('button', { name: 'Retry' }));
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  expect(sidebar().getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
  expect(hosts()).toHaveLength(1);
  expect(cloud()).toHaveLength(1);
});

it('keeps explicit restrictions when a later refresh returns 404', async () => {
  const upstream = await launch(200, config(false, false));
  await screen.findByText(/turned off for this service/);
  expect(sidebar().queryByText('No computers here yet.')).toBeNull();
  upstream.mockImplementation(async () => Response.json({}, { status: 404 }));
  await act(async () => { revalidate(); });
  await screen.findByText(/last known settings/);
  expect(hosts()).toHaveLength(0);
  expect(cloud()).toHaveLength(0);
});

it('keeps a valid catalog on an outage and stops the personal subscription on explicit disable', async () => {
  const upstream = await launch(200, config(true, false));
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  const signal: AbortSignal = hosts()[0][1].signal;
  expect(cloud()).toHaveLength(0);
  upstream.mockImplementation(async () => Response.json({}, { status: 503 }));
  await act(async () => { revalidate(); });
  await screen.findByText(/last known settings/);
  expect(sidebar().getByRole('tab', { name: /Mac.*Offline/ })).toBeTruthy();
  expect(signal.aborted).toBe(false);
  upstream.mockImplementation(async () => Response.json(config(false, true)));
  await act(async () => { revalidate(); });
  await waitFor(() => expect(signal.aborted).toBe(true));
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  expect(sidebar().queryByRole('tab', { name: /Ding/ })).toBeNull();
  expect(cloud()).toHaveLength(1);
});

it('closes both directories on deployment denial and reopens only a freshly enabled source', async () => {
  const upstream = await launch(200, config(true, true));
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  const signal: AbortSignal = hosts()[0][1].signal;
  for (const status of [403, 503, 404]) {
    upstream.mockImplementation(async () => Response.json({}, { status }));
    await act(async () => { revalidate(); });
    await screen.findByText(/check which computers/);
    expect(signal.aborted).toBe(true);
    expect(sidebar().queryByRole('tab', { name: /Ding|Mac|Alpha Machine/ })).toBeNull();
    expect(hosts()).toHaveLength(1);
    expect(cloud()).toHaveLength(1);
  }
  upstream.mockImplementation(async () => Response.json(config(true, false)));
  await act(async () => { revalidate(); });
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  expect(hosts()).toHaveLength(2);
  expect(cloud()).toHaveLength(1);
  expect(sidebar().queryByRole('tab', { name: 'Alpha Machine' })).toBeNull();
});

it('shows the empty state only after successful empty inventories', async () => {
  mocks.apiRaw.mockResolvedValue({ devices: [] });
  projects.mockResolvedValue([]);
  await launch(200, config(true, true));
  await screen.findByText('No computers here yet.');
  expect(hosts()).toHaveLength(1);
  expect(cloud()).toHaveLength(1);
});

it('keeps personal computers and retries when the Cloud directory fails', async () => {
  projects.mockRejectedValueOnce(Object.assign(new Error('unavailable'), { status: 503 }));
  await launch(200, config(true, true));
  await screen.findByRole('tab', { name: /Mac.*Offline/ });
  fireEvent.click(sidebar().getByRole('button', { name: /load Cloud Computers.*Retry/ }));
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  expect(sidebar().getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
  expect(cloud()).toHaveLength(2);
});

it('keeps Cloud Computers and retries when the personal directory fails', async () => {
  mocks.apiRaw.mockRejectedValueOnce(Object.assign(new Error('unavailable'), { status: 503 }));
  await launch(200, config(true, true));
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  fireEvent.click(sidebar().getByRole('button', { name: /load your computers.*Retry/ }));
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  expect(sidebar().getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
  expect(hosts()).toHaveLength(2);
});

it('adopts a published restriction after a rolling upgrade, even when a snapshot claims both sources', async () => {
  const upstream = await launch(404);
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  upstream.mockImplementation(async () => Response.json({ ...config(false, false), directories: 'both' }));
  await act(async () => { revalidate(); });
  await screen.findByText(/turned off for this service/);
  expect(sidebar().queryByRole('tab')).toBeNull();
  expect(hosts()[0][1].signal.aborted).toBe(true);
});


it('requires a live grant after a directory outage and retries only the read', async () => {
  await launch(200, config(true, true));
  const tile = () => sidebar().getByRole('tab', { name: 'Alpha Machine' });
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  projects.mockRejectedValueOnce(Object.assign(new Error('offline'), { status: 503 }));
  await act(async () => { await refreshCloud(); });
  fireEvent.contextMenu(tile());
  const stale = screen.getByRole('menuitem', {
    name: 'Delete computer…', description: 'Couldn’t verify access',
  });
  expect(stale.hasAttribute('disabled')).toBe(true);
  fireEvent.click(stale);
  expect(screen.queryByRole('dialog')).toBeNull();
  const reads = cloud().length;
  const personalReads = hosts().length;
  fireEvent.click(screen.getByRole('menuitem', { name: 'Check access again' }));
  await waitFor(() => expect(cloud().length).toBeGreaterThan(reads));
  await waitFor(() => expect(sidebar().queryByRole('button', { name: /load Cloud Computers.*Retry/ })).toBeNull());
  expect(mocks.deleteProject).not.toHaveBeenCalled();
  expect(hosts()).toHaveLength(personalReads);
  fireEvent.contextMenu(tile());
  fireEvent.click(screen.getByRole('menuitem', { name: 'Delete computer…' }));
  expect(screen.getByRole('dialog', { name: 'Delete cloud computer' })).toBeTruthy();
  expect(mocks.deleteProject).not.toHaveBeenCalled();
});

it('removes an active cloud computer from settings and leaves personal computers intact', async () => {
  await launch(200, config(true, true));
  const tile = await screen.findByRole('tab', { name: 'Alpha Machine' });
  const personal = await screen.findByRole('tab', { name: /Ding.*Online/ });
  fireEvent.contextMenu(personal);
  expect(screen.queryByRole('menuitem', { name: 'Delete computer…' })).toBeNull();
  fireEvent.keyDown(document, { key: 'Escape' });
  fireEvent.contextMenu(tile);
  fireEvent.click(screen.getByRole('menuitem', { name: 'Computer settings' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Delete computer…' }));
  const dialog = screen.getByRole('dialog', { name: 'Delete cloud computer' });
  expect(dialog.textContent).toContain('Alpha Machine');
  expect(mocks.deleteProject).not.toHaveBeenCalled();
  mocks.deleteProject.mockResolvedValueOnce({
    project_id: 'proj-alpha', deletion_job_id: 'job-1', status: 'pending',
  });
  projects.mockResolvedValueOnce([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Delete computer' }));
  await waitFor(() => expect(sidebar().queryByRole('tab', { name: 'Alpha Machine' })).toBeNull());
  expect(sidebar().getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
  expect(document.querySelector('[data-active-machine="proj-alpha"]')).toBeNull();
  expect(mocks.deleteProject.mock.calls).toEqual([['proj-alpha']]);
});

it('keeps an accepted deletion out of the directory even if the next list fails', async () => {
  const other = { ...mocks.projects[0]!, id: 'proj-beta', name: 'Beta Machine' };
  projects.mockResolvedValueOnce([...mocks.projects, other]);
  await launch(200, config(true, true));
  const beta = await screen.findByRole('tab', { name: 'Beta Machine' });
  fireEvent.contextMenu(beta);
  fireEvent.click(screen.getByRole('menuitem', { name: 'Delete computer…' }));
  mocks.deleteProject.mockResolvedValueOnce({
    project_id: 'proj-beta', deletion_job_id: 'job-1', status: 'pending',
  });
  projects.mockRejectedValueOnce(Object.assign(new Error('offline'), { status: 503 }));
  fireEvent.click(screen.getByRole('button', { name: 'Delete computer' }));
  await screen.findByRole('button', { name: /load Cloud Computers.*Retry/ });
  expect(sidebar().queryByRole('tab', { name: 'Beta Machine' })).toBeNull();
  expect(sidebar().getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(mocks.deleteProject.mock.calls).toEqual([['proj-beta']]);
});

it('withdraws a rejected directory even if the next read is a transient outage', async () => {
  await launch(200, config(true, true));
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  const refreshWith = async (status: number) => {
    projects.mockRejectedValueOnce(Object.assign(new Error('Unavailable'), { status }));
    await act(async () => { await refreshCloud(); });
  };
  const project = () => sidebar().queryByRole('tab', { name: 'Alpha Machine' });
  await refreshWith(503);
  expect(project()).not.toBeNull();
  await refreshWith(403);
  expect(project()).toBeNull();
  expect(sidebar().getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
  expect(sidebar().getByRole('button', { name: /load Cloud Computers.*Retry/ })).toBeTruthy();
  await refreshWith(503);
  expect(project()).toBeNull();
  await act(async () => { await refreshCloud(); });
  expect(project()).not.toBeNull();
});

it('recovers the Cloud list after a prolonged outage and reconnect without a manual retry', async () => {
  vi.stubGlobal('fetch', (url: URL | string) => {
    if (url === '/api/deployment') return GET();
    if (String(url) === api + '/.well-known/puppyone') return Promise.resolve(Response.json(config(true, true)));
    throw new Error('Unexpected transport');
  });
  const initial = await getServerDeployment();
  let available = false;
  projects.mockImplementation(async () => {
    if (!available) throw Object.assign(new Error('Unavailable'), { status: 503 });
    return mocks.projects;
  });
  vi.useFakeTimers();
  try {
    render(<SWRConfig value={{ provider: () => new Map() }}><SWRGlobalProvider>
      <DeploymentProvider initial={initial}><AccountQueries><Workspace /></AccountQueries></DeploymentProvider>
    </SWRGlobalProvider></SWRConfig>);
    await act(async () => { await vi.advanceTimersByTimeAsync(100_000); });
    const before = cloud().length;
    expect(before).toBeGreaterThanOrEqual(3);
    available = true;
    await act(async () => {
      window.dispatchEvent(new Event('online'));
      window.dispatchEvent(new Event('focus'));
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(cloud().length).toBeGreaterThan(before);
    expect(sidebar().getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
  } finally { vi.useRealTimers(); }
});

it('does not deduplicate an immediate reconnect against a successful but obsolete directory response', async () => {
  const upstream = await launch(200, config(true, true));
  const machine = () => sidebar().queryByRole('tab', { name: 'Alpha Machine' });
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  // A short link interruption can happen inside the normal SWR deduplication window.
  const reconnect = async () => {
    await act(async () => {
      window.dispatchEvent(new Event('offline'));
      window.dispatchEvent(new Event('online'));
      await new Promise(resolve => setTimeout(resolve, 15));
    });
  };
  projects.mockRejectedValueOnce(Object.assign(new Error('withdrawn'), { status: 403 }));
  await reconnect();
  await waitFor(() => expect(machine()).toBeNull());
  expect(cloud()).toHaveLength(2);
  expect(sidebar().getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
  await reconnect();
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  expect(cloud()).toHaveLength(3);
  upstream.mockImplementation(async () => Response.json({}, { status: 403 }));
  await reconnect();
  await waitFor(() => expect(machine()).toBeNull());
  expect(sidebar().queryByRole('tab', { name: /Ding/ })).toBeNull();
  upstream.mockImplementation(async () => Response.json(config(true, true)));
  await reconnect();
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  await screen.findByRole('tab', { name: 'Alpha Machine' });
});

it('does not restore a previous project grant when the deployment reopens before its catalog', async () => {
  const upstream = await launch(200, config(true, true));
  await screen.findByRole('tab', { name: 'Alpha Machine' });
  upstream.mockImplementation(async () => Response.json({}, { status: 403 }));
  await act(async () => revalidate());
  await screen.findByText(/check which computers/);
  expect(sidebar().queryByRole('tab', { name: 'Alpha Machine' })).toBeNull();
  projects.mockRejectedValueOnce(Object.assign(new Error('unavailable'), { status: 503 }));
  upstream.mockImplementation(async () => Response.json(config(true, true)));
  await act(async () => revalidate());
  await screen.findByRole('button', { name: /load Cloud Computers.*Retry/ });
  expect(sidebar().queryByRole('tab', { name: 'Alpha Machine' })).toBeNull();
  expect(sidebar().getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
  await act(async () => { await refreshCloud(); });
  await screen.findByRole('tab', { name: 'Alpha Machine' });
});

it('discards the response of a project read still in flight when the service withdraws it', async () => {
  let resolve!: (projects: typeof mocks.projects) => void;
  projects.mockReturnValueOnce(new Promise(done => { resolve = done; }));
  const upstream = await launch(200, config(true, true));
  await waitFor(() => expect(cloud()).toHaveLength(1));
  upstream.mockImplementation(async () => Response.json(config(true, false)));
  await act(async () => revalidate());
  await screen.findByRole('tab', { name: /Ding.*Online/ });
  await act(async () => resolve(mocks.projects));
  projects.mockRejectedValueOnce(Object.assign(new Error('unavailable'), { status: 503 }));
  upstream.mockImplementation(async () => Response.json(config(true, true)));
  await act(async () => revalidate());
  await screen.findByRole('button', { name: /load Cloud Computers.*Retry/ });
  expect(sidebar().queryByRole('tab', { name: 'Alpha Machine' })).toBeNull();
});
