import React from 'react';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { mocks, host, mockPersonalComputers } from './shellFixtures';
import { render } from './renderWithDeployment';
import { AdeWorkspaceShell } from '@/features/ade/AdeWorkspaceShell';
import {
  getWorkspacePreferences,
  resetWorkspacePreferencesForTests,
  setAdeLanguage,
  setWorkspaceViewMode,
  setLeftSidebarLayout,
} from '@/lib/workspacePreferences';

async function checkPersonalDrawer(container: HTMLElement) {
  expect(container.querySelector('.ade-chosen-header .lucide-panel-left')).toBeNull();
  const open = () => fireEvent.click(screen.getByRole('button', { name: 'Files and screen' }));
  const close = () => fireEvent.click(screen.getByRole('button', { name: 'Hide right sidebar' }));
  open();
  const drawer = container.querySelector('[data-pane-side="right"] .ade-drawer')!;
  expect(await screen.findByText('README.md')).toBeTruthy();
  expect(drawer.querySelector('.ade-drawer-tabs')?.textContent).toBe('FilesScreen');
  expect(drawer.querySelectorAll('.ade-icon-tile')).toHaveLength(2);
  expect(drawer.querySelector('.ade-drawer-chip-mark svg')).toBeTruthy();
  const search = screen.getByRole('button', { name: 'Search files' });
  expect(search.closest('.ade-drawer-header')).toBeTruthy();
  fireEvent.click(search);
  const input = drawer.querySelector('.ade-subbar-search-input')!;
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: 'Guide' } });
  expect(screen.queryByText('README.md')).toBeNull();
  fireEvent.keyDown(input, { key: 'Escape' });
  expect(screen.getByText('README.md')).toBeTruthy();
  expect(screen.queryByText('Select a file to preview')).toBeNull();
  expect(screen.getByText('Notes')).toBeTruthy();
  expect(screen.queryByRole('combobox', { name: 'Shared folders' })).toBeNull();
  fireEvent.click(screen.getByText('Guide'));
  fireEvent.click(await screen.findByText('Intro.md'));
  expect(await screen.findByText('Personal document')).toBeTruthy();
  close();
  open();
  expect(screen.getByText('Personal document')).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: 'Back to files' }));
  fireEvent.click(screen.getByRole('button', { name: 'Back' }));
  expect(await screen.findByText('Guide')).toBeTruthy();
  const choose = (name: string) => {
    fireEvent.click(screen.getByRole('button', { name: 'Computer actions' }));
    fireEvent.click(screen.getByRole('menuitemradio', { name }));
  };
  choose('List');
  expect(drawer.querySelectorAll('.ade-list-row')).toHaveLength(2);
  choose('Outline');
  fireEvent.click(screen.getByText('Guide'));
  expect(await screen.findByText('Intro')).toBeTruthy();
  expect(host.files).toHaveBeenLastCalledWith({ action: 'list', path: 'Guide' });
  expect(mocks.publishedListDir).not.toHaveBeenCalled();
  close();
}

async function checkHostModelSelection() {
  expect(host.chat.mock.calls.map(([query]) => query)).toContainEqual({ op: 'capabilities', runtime_id: 'antigravity' });
  const model = await screen.findByRole('combobox', { name: 'Model' }) as HTMLSelectElement;
  expect(model.value).toBe('neon');
  expect(model.options).toHaveLength(2);
  const picker = model.closest('.ade-composer-model')!;
  expect(picker.querySelectorAll('svg')).toHaveLength(1);
  expect((screen.getByRole('combobox', { name: 'Reasoning effort' }) as HTMLSelectElement).value).toBe('high');
  expect((screen.getByRole('combobox', { name: 'Mode' }) as HTMLSelectElement).value).toBe('approval:default');
  fireEvent.change(model, { target: { value: 'quick' } });
  expect(screen.queryByRole('combobox', { name: 'Reasoning effort' })).toBeNull();
  expect(picker.querySelectorAll('svg')).toHaveLength(1);
}

async function checkEarlyDraft() {
  mockPersonalComputers();
  let complete!: (value: unknown) => void;
  host.connect.mockReturnValueOnce(new Promise(resolve => { complete = resolve; }));
  const { container } = render(<AdeWorkspaceShell />);
  await waitFor(() => expect(host.connect).toHaveBeenCalledTimes(1));
  expect(container.querySelector('.po-server-skeleton[data-kind="chat"]')).toBeTruthy();
  fireEvent.click(container.querySelector('.ade-chosen-header [aria-label="New chat"]')!);
  const input = container.querySelector('textarea')!;
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: 'Local draft' } });
  expect(container.querySelector('.ade-composer-primary-btn')?.hasAttribute('disabled')).toBe(true);
  await act(async () => complete({ chat: host.chat, files: host.files }));
  await screen.findByRole('combobox', { name: 'Model' });
  expect(container.querySelector('textarea')).toBe(input);
  expect(input.value).toBe('Local draft');
  expect(host.chat.mock.calls.some(([q]) => q.op === 'submit')).toBe(false);
}

async function checkHostSubmission() {
  mockPersonalComputers();
  const original = host.chat.getMockImplementation()!;
  host.chat.mockImplementation(async (query, ...args) => {
    if (query.op !== 'submit') return original(query, ...args);
    return { run: { id: 'new', sessionId: 's', requestId: query.turn.requestId,
      state: 'succeeded', prompt: 'Hello', assistantText: 'OK' } };
  });
  const { container } = render(<AdeWorkspaceShell />);
  await screen.findByText('Existing response');
  const permission = await screen.findByRole('combobox', { name: 'Mode' });
  const model = screen.getByRole('combobox', { name: 'Model' });
  fireEvent.change(model, { target: { value: 'quick' } });
  fireEvent.change(model, { target: { value: 'neon' } });
  fireEvent.change(screen.getByRole('combobox', { name: 'Reasoning effort' }), { target: { value: 'low' } });
  fireEvent.change(permission, { target: { value: 'approval:on-request' } });
  const primary = () => container.querySelector<HTMLButtonElement>('.ade-composer-primary-btn')!;
  expect(primary().disabled).toBe(true);
  expect(primary().dataset.active).toBe('false');
  fireEvent.change(container.querySelector('textarea')!, { target: { value: 'Hello' } });
  expect(primary().disabled).toBe(false);
  expect(primary().dataset.active).toBe('true');
  fireEvent.click(primary());
  expect(primary().disabled).toBe(true);
  expect(primary().dataset.busy).toBe('true');
  await waitFor(() => expect(host.chat).toHaveBeenCalledWith({
    op: 'submit', turn: expect.objectContaining({ sessionId: 's', providerId: 'antigravity',
      modelId: 'neon', effort: 'low', modeId: 'approval:on-request' }),
  }, 's'));
  await waitFor(() => expect(primary().dataset.active).toBe('false'));
  expect(primary().disabled).toBe(true);
  expect((permission as HTMLSelectElement).value).toBe('approval:default');
}

async function openComputerMenu(id = 'proj-alpha') {
  setLeftSidebarLayout('tree');
  mocks.apiRaw.mockResolvedValue([]);
  mocks.publishedListDir.mockResolvedValue({ nodes: [] });
  const view = render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
  const header = await waitFor(() => {
    const target = document.querySelector('[data-ade-machine-header="' + id + '"]');
    expect(target).toBeTruthy();
    return target!;
  });
  fireEvent.contextMenu(header);
  return view;
}

async function requestMachineDeletion() {
  await openComputerMenu();
  fireEvent.click(await screen.findByRole('menuitem', { name: /Delete computer/ }));
  const dialog = screen.getByRole('dialog');
  expect(document.activeElement).toBe(within(dialog).getByText('Cancel'));
  expect(dialog.textContent).toContain('Alpha Machine');
  expect(dialog.textContent).toContain('permanently removed');
  expect(mocks.deleteProject).not.toHaveBeenCalled();
  return dialog;
}

function checkComputerDeletion() {
  it.each(['cancel', 'backdrop', 'Escape'])('does not delete the cloud computer on %s', async action => {
    const dialog = await requestMachineDeletion();
    if (action === 'Escape') fireEvent.keyDown(window, { key: 'Escape' });
    else fireEvent.click(action === 'cancel' ? within(dialog).getByText('Cancel') : dialog.parentElement!);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(mocks.deleteProject).not.toHaveBeenCalled();
  });

  it('deletes exactly the confirmed machine once and locks dismissal until the request settles', async () => {
    let finish!: () => void;
    mocks.deleteProject.mockReturnValueOnce(new Promise<void>(done => { finish = done; }).then(() => ({
      project_id: 'proj-alpha', deletion_job_id: 'job-1', status: 'pending',
    })));
    const dialog = await requestMachineDeletion();
    const confirm = within(dialog).getByRole('button', { name: 'Delete computer' }) as HTMLButtonElement;
    fireEvent.click(confirm);
    expect(confirm.disabled).toBe(true);
    fireEvent.click(confirm);
    fireEvent.click(within(dialog).getByText('Cancel'));
    fireEvent.click(dialog.parentElement!);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.getByRole('dialog')).toBe(dialog);
    expect(mocks.deleteProject.mock.calls).toEqual([['proj-alpha']]);
    finish();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it.each([
    { project_id: 'another-id', status: 'pending' },
    { project_id: 'proj-alpha', status: 'failed' },
    { project_id: 'proj-alpha', status: 'unknown' },
    { project_id: 'proj-alpha' },
  ])('rejects an unsuccessful deletion receipt (%j)', async receipt => {
    mocks.deleteProject.mockResolvedValueOnce(receipt);
    const dialog = await requestMachineDeletion();
    fireEvent.click(within(dialog).getByText('Delete computer'));
    expect(await within(dialog).findByRole('alert')).toBeTruthy();
    expect(document.querySelector('[data-ade-machine-header="proj-alpha"]')).toBeTruthy();
    expect(mocks.deleteProject).toHaveBeenCalledTimes(1);
  });

  it('keeps the computer and confirmation available after deletion fails', async () => {
    mocks.deleteProject.mockRejectedValueOnce(new Error('Delete unavailable'));
    const dialog = await requestMachineDeletion();
    fireEvent.click(within(dialog).getByText('Delete computer'));
    expect(await screen.findByText('Delete unavailable')).toBeTruthy();
    expect(document.querySelector('[data-ade-machine-header="proj-alpha"]')).not.toBeNull();
    fireEvent.click(within(dialog).getByText('Cancel'));
    expect(mocks.deleteProject).toHaveBeenCalledTimes(1);
  });

  it('uses the same confirmation and warning from Computer settings', async () => {
    await openComputerMenu();
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Computer settings' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Delete computer…' }));
    const dialog = screen.getByRole('dialog', { name: 'Delete cloud computer' });
    expect(dialog.textContent).toContain('Alpha Machine');
    expect(dialog.textContent).toContain('permanently removed for everyone');
    fireEvent.click(within(dialog).getByText('Cancel'));
    expect(mocks.deleteProject).not.toHaveBeenCalled();
  });

  it.each(['permission', 'account', 'organization', 'outage'])('discards the confirmation on %s change', async change => {
    const original = mocks.projects;
    try {
      const view = await openComputerMenu();
      fireEvent.click(await screen.findByRole('menuitem', { name: 'Delete computer…' }));
      expect(screen.getByRole('dialog', { name: 'Delete cloud computer' })).toBeTruthy();
      if (change === 'permission') mocks.projects = original.map(p => ({ ...p, capabilities: ['project.read'] }));
      if (change === 'account') mocks.userId = 'user-2';
      if (change === 'organization') {
        mocks.teamWorkspace = true;
        mocks.currentOrgId = 'org-2';
        mocks.projects = original.map(p => ({ ...p, org_id: 'org-2' }));
      }
      if (change === 'outage') mocks.projectsError = { status: 503 };
      view.rerender(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
      expect(screen.queryByRole('dialog', { name: 'Delete cloud computer' })).toBeNull();
      mocks.userId = 'user-1';
      mocks.currentOrgId = 'org-1';
      mocks.projectsError = null;
      mocks.projects = original;
      view.rerender(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
      expect(screen.queryByRole('dialog', { name: 'Delete cloud computer' })).toBeNull();
      expect(mocks.deleteProject).not.toHaveBeenCalled();
    } finally {
      mocks.projects = original;
    }
  });

  it.each([
    { capabilities: undefined },
    { capabilities: ['project.delete', null] },
    { capabilities: 'project.delete' },
  ])(
    'offers a read-only retry for an incomplete capability list (%j)', async ({ capabilities }) => {
      const original = mocks.projects;
      try {
        mocks.projects = original.map(p => ({ ...p, capabilities: capabilities as string[] }));
        await openComputerMenu();
        const action = screen.getByRole('menuitem', {
          name: 'Delete computer…', description: 'Couldn’t verify access',
        });
        expect(action.hasAttribute('disabled')).toBe(true);
        fireEvent.click(screen.getByRole('menuitem', { name: 'Check access again' }));
        expect(screen.queryByRole('dialog')).toBeNull();
        expect(mocks.deleteProject).not.toHaveBeenCalled();
      } finally {
        mocks.projects = original;
      }
    },
  );

  it('deletes an inactive computer without leaving the active computer', async () => {
    const original = mocks.projects;
    try {
      mocks.projects = [...original, { ...original[0]!, id: 'proj-beta', name: 'Beta Machine' }];
      mocks.deleteProject.mockResolvedValueOnce({
        project_id: 'proj-beta', deletion_job_id: 'job-2', status: 'pending',
      });
      const view = await openComputerMenu('proj-beta');
      fireEvent.click(await screen.findByRole('menuitem', { name: 'Delete computer…' }));
      const dialog = screen.getByRole('dialog', { name: 'Delete cloud computer' });
      expect(dialog.textContent).toContain('Beta Machine');
      fireEvent.click(within(dialog).getByText('Delete computer'));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(mocks.deleteProject.mock.calls).toEqual([['proj-beta']]);
      expect(view.container.querySelector('[data-active-machine="proj-alpha"]')).toBeTruthy();
    } finally {
      mocks.projects = original;
    }
  });
}

function checkCloudLauncher() {
  mocks.teamWorkspace = true;
  mocks.apiRaw.mockResolvedValue([]);
  mocks.publishedListDir.mockResolvedValue({ nodes: [] });
  const { container } = render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
  const stage = container.querySelector<HTMLElement>('.ade-launcher-column')!;
  expect(within(stage).getByRole('heading').textContent).toBe('What do you want to do today?');
  expect(stage.querySelector('.ade-place-trigger-name')?.textContent).toBe('Alpha Machine');
  expect(stage.querySelector('.ade-place-trigger')?.getAttribute('title')).toContain('Design');
  expect(stage.querySelector('p, .ade-visibility-toggle')).toBeNull();
  const input = within(stage).getByPlaceholderText('Ask PuppyOne Agent…');
  fireEvent.change(input, { target: { value: 'Local draft' } });
  expect(stage.querySelector('.ade-composer-primary-btn')?.hasAttribute('disabled')).toBe(false);
  act(() => setAdeLanguage('zh'));
  expect(within(stage).getByPlaceholderText('向 PuppyOne Agent 提问…')).toBe(input);
  expect(within(stage).getByDisplayValue('Local draft')).toBeTruthy();
  expect(mocks.apiStream).not.toHaveBeenCalled();
}

function checkOfflineComputer() {
  it('shows the offline computer and no chat actions, without starting a connection', async () => {
    mockPersonalComputers();
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    fireEvent.click(screen.getByRole('tab', { name: /Mac.*Offline/ }));
    const notice = screen.getByText('Mac is offline').closest('[role=status]')!;
    expect(notice.querySelector('svg')?.getAttribute('width')).toBe('44');
    expect(notice.querySelector('button')).toBeNull();
    expect(container.querySelector('.ade-chosen-header button:disabled')).toBeTruthy();
    expect(container.querySelector('.po-server-presence')?.textContent).toBe('Offline');
    fireEvent.keyDown(window, { key: 'n', altKey: true });
    fireEvent.keyDown(window, { key: 'k', metaKey: true });
    expect(container.querySelector('.ade-space-row, .ade-sidebar-search, textarea')).toBeNull();
    act(() => setAdeLanguage('zh'));
    expect(screen.getByText('Mac 已离线')).toBeTruthy();
    expect(container.querySelector('.po-server-presence')?.textContent).toBe('离线');
    expect(host.connect).toHaveBeenCalledTimes(1);
  });

  it('keeps authorized titles during a drop, stops the drawer spinner and restores the active chat', async () => {
    const id = mockPersonalComputers();
    const inventory = await mocks.apiRaw('/api/v1/hosts');
    const device = inventory.devices.find((item: { id: string }) => item.id === id);
    const capabilities = ['folder.read', 'folder.write', 'folder.agent'];
    const folders = [{ ...device.folders[0], name: 'Home', is_home: true, capabilities },
      { ...device.folders[0], id: 'a0000000-0000-4000-8000-000000000007', name: 'Shared' }];
    const refresh = async (online: boolean, agent = true) => {
      mocks.apiRaw.mockResolvedValueOnce({ devices: [{ ...device, online, last_seen_at: new Date(Date.now() - 7200000).toISOString(),
        folders: agent ? folders : [{ ...folders[0], capabilities: ['folder.read'] }],
      }] });
      await act(async () => { window.dispatchEvent(new Event('focus')); });
    };
    mocks.apiRaw.mockResolvedValueOnce({ devices: [{ ...device, folders }] });
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    fireEvent.click(screen.getByRole('button', { name: 'Older chat' }));
    fireEvent.change(container.querySelector('textarea')!, { target: { value: 'Pending local edit' } });
    fireEvent.click(screen.getByRole('button', { name: 'Files and screen' }));
    await refresh(false);
    expect(screen.getByText('Ding is offline')).toBeTruthy();
    expect(screen.getByText('Offline · Last online 2 hours ago')).toBeTruthy();
    expect(container.querySelector('.po-server-path')?.textContent).toBe('SharedFiles only');
    expect(container.querySelector('.po-server-unavailable')?.textContent).toBe('DingFiles');
    expect(screen.getByText('Older chat').closest('[aria-disabled=true]')).toBeTruthy();
    expect(screen.queryByText('Existing response')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Search files' })).toBeNull();
    await refresh(true);
    await screen.findByText('Existing response');
    expect(container.querySelector('textarea')?.value).toBe('Pending local edit');
    await refresh(false);
    await refresh(false, false);
    expect(screen.queryByText('Older chat')).toBeNull();
    await refresh(false);
    expect(screen.queryByText('Older chat')).toBeNull();
    await refresh(true);
    await screen.findByText('Existing response');
    expect(screen.getByRole('button', { name: 'Older chat' }).getAttribute('aria-pressed')).toBe('true');
    expect(container.querySelector('textarea')?.value).toBe('');
    expect(container.querySelector('.po-server-presence, .po-server-notice, .po-server-unavailable')).toBeNull();
    expect(host.connect).toHaveBeenCalledTimes(3);
  });

  it('offers retry on connection failure and reconnects instead of reporting offline', async () => {
    mockPersonalComputers();
    host.connect.mockRejectedValueOnce(new Error('failed'));
    const { container } = render(<AdeWorkspaceShell />);
    const retry = await screen.findByRole('button', { name: 'Retry' });
    expect(container.querySelector('.po-server-notice strong')?.textContent).toBe('Ding');
    expect(container.querySelector('.po-server-presence')).toBeNull();
    fireEvent.click(retry);
    await screen.findByText('Existing response');
    expect(host.connect).toHaveBeenCalledTimes(2);
  });
}

function checkComputerEntry() {
  it('keeps a cloud retry tile across a gateway outage and drops it on explicit denial', async () => {
    mockPersonalComputers();
    const first = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    first.unmount();
    mocks.projectsError = { status: 502 };
    const next = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    expect(screen.getByRole('tab', { name: /Alpha Machine.*Retry/ })).toBeTruthy();
    mocks.projectsError = { status: 403 };
    next.rerender(<AdeWorkspaceShell />);
    expect(screen.queryByRole('tab', { name: /Alpha Machine/ })).toBeNull();
    expect(screen.getByText('Existing response')).toBeTruthy();
  });

  it('retries an interrupted handshake once without repeating an access denial', async () => {
    mockPersonalComputers();
    host.connect.mockRejectedValueOnce(new Error('disconnected')).mockRejectedValueOnce(new Error('not_allowed'));
    vi.useFakeTimers();
    try {
      render(<AdeWorkspaceShell />);
      const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
      await advance(0);
      expect(host.connect).toHaveBeenCalledTimes(1);
      await advance(1000);
      await advance(5000);
      expect(host.connect).toHaveBeenCalledTimes(2);
      expect(screen.getByRole('tab', { name: /Ding.*Online/ }).getAttribute('aria-selected')).toBe('true');
    } finally { vi.useRealTimers(); }
  });

  it('paints both cached icon sets and validates a queued switch before entering the cloud project', async () => {
    mockPersonalComputers();
    const first = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    first.unmount();
    mocks.projectsLoading = true;
    const second = render(<AdeWorkspaceShell />);
    expect(screen.getAllByRole('tab')).toHaveLength(3);
    expect(screen.getByRole('tab', { name: /Ding.*Loading/ }).getAttribute('aria-selected')).toBe('true');
    fireEvent.click(screen.getByRole('tab', { name: /Alpha Machine.*Loading/ }));
    expect(second.container.querySelector('[data-active-machine]')).toBeNull();
    expect(host.connect).toHaveBeenCalledTimes(1);
    mocks.projectsLoading = false;
    second.rerender(<AdeWorkspaceShell />);
    const chosen = await screen.findByRole('tab', { name: 'Alpha Machine' });
    expect(chosen.getAttribute('aria-selected')).toBe('true');
    expect(host.connect).toHaveBeenCalledTimes(1);
  });

  it('joins fast device icons with slower cloud rows and keeps the choice when another computer comes online', async () => {
    const id = mockPersonalComputers();
    localStorage.setItem('puppyone.ade.host.user-1', id);
    mocks.projectsLoading = true;
    const view = render(<AdeWorkspaceShell />);
    await act(async () => {});
    expect(view.container.querySelector('.ade-sidebar-skeleton')).toBeTruthy();
    expect(view.container.querySelector('.ade-computer-tile, [data-home-view]')).toBeNull();
    mocks.projectsLoading = false;
    view.rerender(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    const request = mocks.apiRaw.getMockImplementation()!;
    const { devices } = await request('/api/v1/hosts');
    mocks.apiRaw.mockResolvedValueOnce({ devices: [{ ...devices[0], online: true }, devices[1]] });
    await act(async () => { window.dispatchEvent(new Event('focus')); });
    expect(screen.getByRole('tab', { name: /Mac.*Online/ })).toBeTruthy();
    expect(screen.getByRole('tab', { name: /Ding.*Online/ }).getAttribute('aria-selected')).toBe('true');
    expect(host.connect).toHaveBeenCalledTimes(1);
  });

  it('renders an explicit project route while its full switcher is still loading', async () => {
    const id = mockPersonalComputers();
    localStorage.setItem('puppyone.ade.host.user-1', id);
    const { container } = render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
    expect(container.querySelector('textarea')).toBeTruthy();
    expect(container.querySelector('.ade-computer-tile, [data-home-view]')).toBeNull();
    expect((await screen.findByRole('tab', { name: 'Alpha Machine' })).getAttribute('aria-selected')).toBe('true');
    expect(screen.getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
    expect(host.connect).not.toHaveBeenCalled();
  });

  it('does not paint a cloud-only switcher or overview when the device directory is slower', async () => {
    mockPersonalComputers();
    const request = mocks.apiRaw.getMockImplementation()!;
    let release!: () => void;
    const pending = new Promise<void>(done => { release = done; });
    mocks.apiRaw.mockImplementation(async (path: string) => {
      if (path === '/api/v1/hosts') await pending;
      return request(path);
    });
    const { container } = render(<AdeWorkspaceShell />);
    expect(container.querySelector('.ade-sidebar-skeleton')).toBeTruthy();
    expect(container.querySelector('.ade-computer-tile, [data-home-view]')).toBeNull();
    expect(mocks.apiRaw.mock.calls.some(([path]) => path.includes('/host/sessions'))).toBe(false);
    await act(async () => release());
    await screen.findByText('Existing response');
    expect(screen.getAllByRole('tab').map(tab => tab.getAttribute('aria-label'))).toEqual([
      expect.stringMatching(/Mac.*Offline/), expect.stringMatching(/Ding.*Online/), 'Alpha Machine',
    ]);
  });

  it('keeps the same chat and draft across missed polls and honors an actual device removal', async () => {
    mockPersonalComputers();
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    const composer = container.querySelector('textarea')!;
    fireEvent.change(composer, { target: { value: 'Keep this draft' } });
    for (const failure of [new Error('timeout'), { status: 499 }, { status: 503 }]) {
      mocks.apiRaw.mockRejectedValueOnce(failure);
      await act(async () => { window.dispatchEvent(new Event('focus')); });
      expect(container.querySelector('textarea')).toBe(composer);
      expect(composer.value).toBe('Keep this draft');
      expect(container.querySelector('[data-home-view], [data-home-nav]')).toBeNull();
    }
    expect(host.connect).toHaveBeenCalledTimes(1);
    mocks.apiRaw.mockResolvedValueOnce({ devices: [] });
    await act(async () => { window.dispatchEvent(new Event('focus')); });
    expect(screen.queryByText('Existing response')).toBeNull();
    expect(screen.getByRole('tab', { name: 'Alpha Machine' }).getAttribute('aria-selected')).toBe('true');
    expect(container.querySelector('[data-home-view]')).toBeNull();
  });

  it('restores offline and cloud choices on reload, including in rail mode', async () => {
    mockPersonalComputers();
    setLeftSidebarLayout('computer_rail');
    const first = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    fireEvent.click(screen.getByRole('tab', { name: /Mac.*Offline/ }));
    first.unmount();
    const second = render(<AdeWorkspaceShell />);
    expect(screen.getByRole('tab', { name: /Mac.*Loading/ }).getAttribute('aria-selected')).toBe('true');
    expect((await screen.findByRole('tab', { name: /Mac.*Offline/ })).getAttribute('aria-selected')).toBe('true');
    expect(second.container.querySelector('.ade-computer-rail')).toBeTruthy();
    expect(host.connect).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('tab', { name: 'Alpha Machine' }));
    second.unmount();
    const third = render(<AdeWorkspaceShell />);
    const alpha = await screen.findByRole('tab', { name: 'Alpha Machine' });
    expect(alpha.getAttribute('aria-selected')).toBe('true');
    fireEvent.keyDown(window, { key: 's', altKey: true });
    expect(third.container.querySelector('[data-home-view], [data-home-nav]')).toBeNull();
    expect(screen.getByRole('tab', { name: /Ding.*Online/ })).toBeTruthy();
    expect(host.connect).toHaveBeenCalledTimes(1);
  });
}

describe('Web ADE Shell End-to-End Interactions', () => {
  it.each(['editor', 'terminal', 'input', 'composer', 'dialog', 'menu', 'remote screen', 'handled', 'repeat', 'IME', 'Safari IME', 'workspace'])(
    'respects keyboard ownership: %s', async surface => {
      mocks.apiRaw.mockResolvedValue([]);
      mocks.publishedListDir.mockResolvedValue({ nodes: [] });
      setWorkspaceViewMode('ade');
      const { container } = render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
      const composer = container.querySelector('textarea')!;
      expect(composer).toBeTruthy();
      const target = surface === 'composer' ? composer : document.createElement(surface === 'input' ? 'input' : 'div');
      if (target !== composer) container.append(target);
      if (surface === 'editor') target.setAttribute('contenteditable', 'true');
      if (surface === 'terminal') target.className = 'xterm';
      if (surface === 'remote screen') target.setAttribute('role', 'application');
      if (surface === 'menu' || surface === 'dialog') target.setAttribute('role', surface);
      if (surface === 'handled') target.addEventListener('keydown', event => event.preventDefault());
      const press = (key: string, modifiers: KeyboardEventInit) => fireEvent.keyDown(target, {
        key, ...modifiers, repeat: surface === 'repeat', isComposing: surface === 'IME', keyCode: surface === 'Safari IME' ? 229 : 0,
      });
      press('ArrowRight', { altKey: true, shiftKey: true });
      expect(container.querySelectorAll('.ade-composer-textarea')).toHaveLength(surface === 'workspace' ? 2 : 1);
      press('a', { ctrlKey: true, shiftKey: true });
      expect(getWorkspacePreferences().workspaceView).toBe(surface === 'workspace' ? 'ide' : 'ade');
    },
  );

  describe('computer entry and refresh', checkComputerEntry);
  describe('offline personal computer', checkOfflineComputer);

  it('keeps just the title, computer and personal prompt in a team cloud launcher', checkCloudLauncher);

  it('opens the desktop shell on the most recent Host chat without a second authorization screen', async () => {
    const id = mockPersonalComputers();
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    const sidebar = container.querySelector('.ade-sidebar')!;
    expect(sidebar.querySelector('.ade-computer-grid')).toBeTruthy();
    expect(sidebar.querySelector('.ade-account-footer-btn')).toBeTruthy();
    expect(screen.getByRole('tab', { name: 'Alpha Machine' })).toBeTruthy();
    expect(screen.getByRole('tab', { name: /Ding.*Windows.*Online/ }).getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByText('Connect this browser')).toBeNull();
    expect(screen.queryByText('Select a chat')).toBeNull();
    expect(sidebar.querySelector('.lucide-search')).toBeNull();
    expect(sidebar.querySelector('.ade-space-row .ade-space-hover-actions .lucide-plus')).toBeTruthy();
    const rowMark = sidebar.querySelector<HTMLElement>('.ade-card-row .ade-agent-mask')!;
    const titleMark = container.querySelector<HTMLElement>('.ade-bench-main .ade-pane-identity .ade-agent-mask')!;
    expect(rowMark.style.maskImage).toContain('acp/antigravity/monochrome.svg');
    expect(titleMark.style.maskImage).toBe(rowMark.style.maskImage);
    expect(rowMark.style.width).toBe('16px');
    expect(titleMark.style.width).toBe('14px');
    expect(titleMark.parentElement?.style.width).toBe('16px');
    const composer = container.querySelector('.ade-composer-textarea') as HTMLTextAreaElement;
    expect(composer).toBeTruthy();
    expect(composer.rows).toBe(1);
    await checkHostModelSelection();
    expect(screen.getByRole('button', { name: 'Older chat' }).querySelector('.ade-agent-mask')?.getAttribute('style'))
      .toContain('built-in-agent.svg');
    fireEvent.change(composer, { target: { value: 'Unsent' } });
    expect(host.files).not.toHaveBeenCalled();
    await checkPersonalDrawer(container);
    expect(composer.value).toBe('Unsent');
    await act(async () => host.connect.mock.calls[0][2].abort());
    await waitFor(() => expect(host.connect).toHaveBeenCalledTimes(2));
    expect(container.querySelector('textarea')).toBe(composer);
    expect(composer.value).toBe('Unsent');
    fireEvent.click(screen.getByRole('button', { name: 'Older chat' }));
    expect(container.querySelector('textarea')?.value).toBe('');
    fireEvent.click(screen.getByRole('button', { name: 'Steam' }));
    expect(container.querySelector('textarea')?.value).toBe('Unsent');
    expect(screen.getByText('Existing response')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Older chat' }));
    fireEvent.click(screen.getByRole('tab', { name: /Mac.*macOS.*Offline/ }));
    expect(screen.queryByText('Existing question')).toBeNull();
    expect(screen.getByRole('tab', { name: /Ding.*Windows.*Online/ })).toBeTruthy();
    expect(host.connect).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('tab', { name: /Ding.*Windows.*Online/ }));
    expect((await screen.findByRole('button', { name: 'Older chat' })).getAttribute('aria-pressed')).toBe('true');
    expect(host.chat.mock.calls.some(([request]) => request.op === 'submit')).toBe(false);
    expect(mocks.apiRaw.mock.calls.some(([path]) => path.includes(id))).toBe(false);
    expect(container.querySelector('[data-home-nav], [data-home-view]')).toBeNull();
    expect(container.querySelector('.ade-bench-main')).toBeTruthy();
    expect(container.querySelector('.ade-computer-tile')?.getAttribute('aria-label')).toMatch(/Mac/);
  });

  it('keeps New chat usable while the Host is connecting without overwriting its draft', checkEarlyDraft);
  it('sends model, effort and permission to the bound Host and clears one-turn approval', checkHostSubmission);

  describe('deleting a cloud computer', checkComputerDeletion);

  it('defaults the workspace view to ADE like the desktop and switches cleanly to IDE and back', () => {
    resetWorkspacePreferencesForTests();
    expect(getWorkspacePreferences().workspaceView).toBe('ade');
    setWorkspaceViewMode('ide');
    expect(getWorkspacePreferences().workspaceView).toBe('ide');
    setWorkspaceViewMode('ade');
    expect(getWorkspacePreferences().workspaceView).toBe('ade');
  });

  it('rechecks denied screen access without activating the machine or buying credits', async () => {
    let entitled = false;
    mocks.publishedListDir.mockResolvedValue({ nodes: [], total: 0 });
    mocks.apiRaw.mockImplementation(async (path: string) => {
      if (path.endsWith('/workbench')) {
        return { workspace: {
          id: 'wb-1', generation: 'gen1', project_id: 'proj-alpha', state: 'running',
          sandbox: {
            desktop_entitled: entitled,
            features: [{ id: 'screen_stream', enabled: false, installed: false, reason: 'not_installed' }],
          },
        } };
      }
      return [];
    });
    render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
    fireEvent.click(await screen.findByRole('button', { name: 'Screen' }));
    expect(await screen.findByText('Upgrade to unlock Cloud Screen')).toBeTruthy();
    entitled = true;
    fireEvent.click(screen.getByRole('button', { name: 'Check again' }));
    expect(await screen.findByText('Activate Cloud Screen')).toBeTruthy();
    expect(mocks.apiRaw.mock.calls.some(([url]) => /workbench\/(sandbox|screen\/session)$/.test(url))).toBe(false);
  });

  it.each([
    [{ code: 'desktop_plan_required' }, 'Upgrade to unlock Cloud Screen'],
    [{ code: 402, data: { code: 'desktop_plan_required' } }, 'Upgrade to unlock Cloud Screen'],
    [{ code: 503, data: { code: 'desktop_entitlement_unavailable' } }, 'Could not verify Cloud Screen access. Please try again.'],
  ])('handles the HTTP error detail for %s without retrying a rejected screen ticket', async (detail, message) => {
    mocks.publishedListDir.mockResolvedValue({ nodes: [], total: 0 });
    mocks.apiRaw.mockImplementation(async (path: string) => {
      if (path.endsWith('/workbench')) {
        return { workspace: {
          id: 'wb-1', generation: 'gen1', project_id: 'proj-alpha', state: 'running',
          sandbox: { features: [{ id: 'screen_stream', enabled: true, installed: true }] },
        } };
      }
      if (path.endsWith('/agent-compute')) {
        return { personal_agent: { id: 'personal', state: 'running', project_id: 'proj-alpha' } };
      }
      if (path.endsWith('/screen/session')) {
        throw Object.assign(new Error('Ticket refused'), { detail });
      }
      return [];
    });
    render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
    fireEvent.click(await screen.findByRole('button', { name: 'Screen' }));
    expect(await screen.findByText(message)).toBeTruthy();
    expect(mocks.apiRaw.mock.calls.filter(([url]) => url.endsWith('/screen/session'))).toHaveLength(1);
  });

  it('loads files cleanly via published fallback on live 500 without retrying agent-config in a loop', async () => {
    setLeftSidebarLayout('tree');
    mocks.apiRaw.mockImplementation(async (endpoint: string) => {
      if (endpoint.includes('/api/v1/agent-config?')) {
        return { code: 0, data: [{ id: 'agent-default', is_default: true }] };
      }
      if (endpoint.includes('/host/sessions')) {
        return [];
      }
      if (endpoint.endsWith('/workbench/files?generation=gen-err&path=')) {
        throw Object.assign(new Error('workbench_provider_authentication'), { status: 500 });
      }
      if (endpoint.endsWith('/workbench')) {
        return {
          workspace: {
            id: 'wb-1',
            generation: 'gen-err',
            project_id: 'proj-alpha',
            state: 'running',
            target_ref: 'workspace',
            sandbox: {
              profile: 'base',
              features: [{ id: 'screen_stream', enabled: false, installed: false, reason: 'not_installed' }],
            },
          },
        };
      }
      if (endpoint.endsWith('/workbench/presence')) {
        throw Object.assign(new Error('Not Found'), { status: 404 });
      }
      if (endpoint.endsWith('/workbench/sandbox')) {
        return {
          profile: 'desktop',
          features: [{ id: 'screen_stream', enabled: true, installed: true, reason: null }],
        };
      }
      return {};
    });

    mocks.publishedListDir.mockResolvedValue({
      nodes: [
        { id: 'n1', name: 'README.md', path: 'README.md', type: 'markdown', size_bytes: 42 },
        { id: 'n2', name: 'docs', path: 'docs', type: 'folder', children_count: 2 },
      ],
      total: 2,
    });

    render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);

    // Blank launcher + Files + Screen header tabs appear immediately
    expect(screen.getByText('What do you want to do today?')).toBeTruthy();
    const header = document.querySelector<HTMLElement>('.ade-drawer-header')!;
    const resources = within(header).getByRole('navigation', { name: 'Computer surfaces' });
    expect(header.firstElementChild).toBe(resources);
    expect(header.lastElementChild?.getAttribute('aria-label')).toBe('Hide right sidebar');
    expect(within(resources).getAllByRole('button').map(tab => tab.textContent)).toEqual(['Files', 'Screen']);
    expect(within(resources).getByRole('button', { name: 'Files', pressed: true })).toBeTruthy();
    expect(within(header).getByRole('button', { name: 'Search files' })).toBeTruthy();

    // Files fall back transparently from live 500 to Git published content tree & render Rust tactile SVG tiles
    await waitFor(() => {
      expect(screen.getByText('README.md')).toBeTruthy();
      expect(screen.getByText('docs')).toBeTruthy();
    });
    const drawer = screen.getByLabelText('Computer inspector');
    expect(drawer.querySelector('.ade-files-browser[data-desk], .ade-files-browser[data-power]')).toBeNull();
    const layeredTiles = Array.from(
      drawer.querySelectorAll<HTMLElement>('.ade-file-tile-wrap[data-layered="true"]'),
    );
    expect(layeredTiles.map(tile => tile.dataset.tileKind)).toEqual(
      expect.arrayContaining(['folder', 'markdown']),
    );
    expect(drawer.querySelector('.ade-tile-part-flap')).toBeTruthy();
    expect(drawer.querySelector('.ade-tile-part-curl')).toBeTruthy();

    // Clicking "New chat" on the machine NEVER adds a blank "New chat" card row to the Left Sidebar
    const sidebar = screen.getByLabelText('Agent sidebar');
    fireEvent.click(within(sidebar).getByRole('button', { name: 'New chat here' }));
    expect(sidebar.querySelectorAll('.ade-card-row')).toHaveLength(0);
    expect(within(sidebar).getByText('Empty')).toBeTruthy();

    // Agent config was fetched exactly ONCE (zero retry loop!)
    const agentConfigCalls = mocks.apiRaw.mock.calls.filter(c =>
      String(c[0]).includes('/api/v1/agent-config?'),
    );
    expect(agentConfigCalls).toHaveLength(1);

    // Switch to Cloud Screen tab -> shows Rust Activate Cloud Screen card
    fireEvent.click(screen.getByRole('button', { name: 'Screen' }));
    expect(within(header).queryByRole('button', { name: 'Search files' })).toBeNull();
    await waitFor(() => {
      expect(screen.getByText('Activate Cloud Screen')).toBeTruthy();
    });

    // Clicking Activate Screen calls PUT /workbench/sandbox with desktop + screen_stream
    fireEvent.click(screen.getByRole('button', { name: 'Activate Screen' }));
    await waitFor(() => {
      const sandboxPut = mocks.apiRaw.mock.calls.find(
        c => String(c[0]).endsWith('/workbench/sandbox') && (c[1] as RequestInit)?.method === 'PUT',
      );
      expect(sandboxPut).toBeTruthy();
      expect(JSON.parse(String((sandboxPut?.[1] as RequestInit)?.body))).toEqual({
        desktop: true,
        screen_stream: true,
        apply_now: true,
      });
    });

    // Overflow ··· menu in ContextDrawer exposes Rust exact labels & view modes
    fireEvent.click(within(drawer).getByRole('button', { name: 'Computer actions' }));
    expect(within(drawer).queryByText('Icons')).toBeNull();
    fireEvent.click(within(drawer).getByRole('button', { name: 'Computer actions' }));
    fireEvent.click(within(drawer).getByRole('button', { name: 'Files' }));
    fireEvent.click(within(drawer).getByRole('button', { name: 'Computer actions' }));
    const hidden = within(drawer).getByRole('menuitemcheckbox', { name: 'Show hidden files' });
    fireEvent.click(hidden);
    expect(getWorkspacePreferences().adeShowHiddenFiles).toBe(true);
    expect(within(drawer).getByText('Icons')).toBeTruthy();
    expect(within(drawer).getByText('List')).toBeTruthy();
    expect(within(drawer).getByText('Outline')).toBeTruthy();
    expect(within(drawer).getByText('History')).toBeTruthy();
    expect(within(drawer).getByText('Access')).toBeTruthy();
    expect(within(drawer).getByText('Cloud Computer settings')).toBeTruthy();
    expect(within(drawer).getByText('Hide right sidebar')).toBeTruthy();
  });
});
