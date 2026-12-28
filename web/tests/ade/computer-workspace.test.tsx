import React from 'react';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { AdeLibraryStore } from '@/features/ade/store/libraryStore';
import { mocks, host, mockPersonalComputers } from './shellFixtures';
import { render } from './renderWithDeployment';
import { session } from '../agent/fixtures';
import { AdeWorkspaceShell } from '@/features/ade/AdeWorkspaceShell';
import { setLeftSidebarLayout } from '@/lib/workspacePreferences';

describe('Web computer workspace', () => {
  it('uses the same controls on both computers without carrying a folded group, search or chat across', async () => {
    mockPersonalComputers();
    const reading = vi.spyOn(AdeLibraryStore.prototype, 'setReadingCard');
    const request = mocks.apiRaw.getMockImplementation()!;
    mocks.apiRaw.mockImplementation(async (path: string) => {
      if (path.includes('/host/sessions?')) return { sessions: [{ ...session, title: 'Cloud project' }] };
      if (path.includes('/host/sessions/session-1/runs')) return { session, runs: [] };
      return request(path);
    });
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    const sidebar = () => screen.getByLabelText('Agent sidebar');
    const group = () => within(sidebar()).getByRole('button', { name: /^Chats/, expanded: true });
    const scrollStyle = () => sidebar().querySelector<HTMLElement>('.ade-sidebar-scroll')!.style;
    const assertLayout = () => {
      expect(scrollStyle().getPropertyValue('--ade-under-header')).toBe('8px');
      expect(scrollStyle().getPropertyValue('--ade-under-account')).toBe('10px');
      expect(sidebar().querySelectorAll('[role=tab][aria-selected=true]')).toHaveLength(1);
      expect(sidebar().querySelector('.ade-session-list .ade-space-row .ade-space-chevron')).toBeTruthy();
      expect(sidebar().querySelector('.ade-card-row [data-navigation]')).toBeTruthy();
      expect(container.querySelector('.ade-bench-main .ade-pane-title')).toBeTruthy();
      expect(container.querySelector('.ade-composer-frame + .ade-composer-controls .ade-composer-model')).toBeTruthy();
      expect(container.querySelector('textarea')?.rows).toBe(1);
      expect(container.querySelector('textarea')?.placeholder).toBe('Reply');
    };
    assertLayout();
    fireEvent.click(group());
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true });
    const input = await within(sidebar()).findByRole('textbox');
    expect(scrollStyle().getPropertyValue('--ade-under-header')).toBe('0px');
    expect(scrollStyle().getPropertyValue('--ade-under-account')).toBe('0px');
    fireEvent.change(input, { target: { value: 'older' } });
    expect(group()).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Alpha Machine' }));
    await waitFor(() => expect(sidebar().querySelector('.ade-card-title')?.textContent).toBe('Cloud project'));
    expect(sidebar().querySelector('.ade-sidebar-search')).toBeNull();
    expect(group()).toBeTruthy();
    fireEvent.click(sidebar().querySelector('.ade-card-row')!);
    await waitFor(() => expect(container.querySelector('.ade-pane-title')?.textContent).toBe('Cloud project'));
    assertLayout();
    expect(reading).toHaveBeenLastCalledWith(expect.any(String));
    fireEvent.click(screen.getByRole('tab', { name: /Ding.*Online/ }));
    await screen.findByText('Existing response');
    expect(reading).toHaveBeenLastCalledWith(null);
    expect(group()).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Alpha Machine' }));
    await waitFor(() => expect(sidebar().querySelector('.ade-card-title')?.textContent).toBe('Cloud project'));
    fireEvent.click(sidebar().querySelector('.ade-space-hover-actions button')!);
    expect(container.querySelector('.ade-launcher-column textarea')).toBeTruthy();
    expect(host.chat.mock.calls.some(([request]) => request.op === 'submit')).toBe(false);
  });

  it('only offers the unscoped Host action on Chats even when a saved group comes first', async () => {
    mockPersonalComputers();
    const chat = host.chat.getMockImplementation()!;
    host.chat.mockImplementation(async (request, ...args) => {
      const result = await chat(request, ...args);
      if (request.op === 'project_directory') result.directory.projects = [
        { id: 'custom', name: 'Design', kind: 'custom' }, { id: 'p', name: 'Chats', kind: 'chats' },
      ];
      return result;
    });
    const { container } = render(<AdeWorkspaceShell />);
    await screen.findByText('Existing response');
    const [custom, chats] = container.querySelectorAll('.ade-space-row');
    expect(custom.textContent).toBe('Design');
    expect(custom.querySelector('.ade-space-hover-actions')).toBeNull();
    fireEvent.click(chats.querySelector('.ade-space-hover-actions button')!);
    expect(container.querySelector('.ade-launcher-column textarea')).toBe(document.activeElement);
  });

  it.each(['default', 'machine_sections', 'two_line', 'computer_rail'] as const)(
    'respects the selected sidebar layout on a personal computer (%s)', async layout => {
      mockPersonalComputers();
      setLeftSidebarLayout(layout);
      render(<AdeWorkspaceShell />);
      await screen.findByText('Existing response');
      const sidebar = screen.getByLabelText('Agent sidebar');
      expect(sidebar.getAttribute('data-layout')).toBe(layout);
      expect(within(sidebar).getByText('Older chat')).toBeTruthy();
    },
  );
});
