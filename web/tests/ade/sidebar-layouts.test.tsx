import React from 'react';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { render } from './renderWithDeployment';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdeWorkspaceShell } from '@/features/ade/AdeWorkspaceShell';
import {
  resetWorkspacePreferencesForTests,
  getWorkspacePreferences,
  updateWorkspacePreferences,
  type AdeSidebarLayoutMode,
} from '@/lib/workspacePreferences';
import { hydrateLibraryState } from '@/features/ade/store/libraryPersistence';
import { compactTime } from '@/features/ade/sidebar/sidebarHelpers';
import { DrawerActionTarget, ScreenSizeButton } from '@/features/ade/drawer/DrawerHeader';
import { ComputerHeader } from '@/features/ade/sidebar/ComputerHeader';
import { cloudScreenAccess } from '@/features/ade/computer/power';
import { translateAde } from '@/features/ade/i18n';

const mocks = vi.hoisted(() => ({
  apiRaw: vi.fn(),
  projects: [
    {
      id: 'proj-alpha',
      org_id: 'org-1',
      name: 'Alpha Machine',
      description: '',
      visibility: 'private',
      updated_at: '2026-12-05T10:00:00Z',
      capabilities: ['project.read', 'content.write', 'project.settings.manage', 'project.delete'],
    },
    {
      id: 'proj-beta',
      org_id: 'org-1',
      name: 'Beta Machine',
      description: '',
      visibility: 'private',
      updated_at: '2026-12-04T10:00:00Z',
      capabilities: ['project.read', 'content.write', 'project.settings.manage', 'project.delete'],
    },
  ],
}));

vi.mock('next-themes', () => ({ useTheme: () => ({ resolvedTheme: 'dark', setTheme: vi.fn() }) }));
vi.mock('@/contexts/AccountProvider', () => ({
  useAuth: () => ({
    session: { revision: 1, user: { id: 'user-1', email: 'dev@puppyone.ai', user_metadata: { name: 'Dev' } } },
    userId: 'user-1',
    isAuthReady: true,
  }),
}));
vi.mock('@/contexts/OrganizationContext', () => ({
  useOrganization: () => ({
    orgs: [{ id: 'org-1', name: 'Personal', type: 'personal', member_count: 1 }],
    currentOrg: { id: 'org-1', name: 'Personal', type: 'personal', member_count: 1 },
    switchOrg: vi.fn(),
    refreshOrgs: vi.fn(),
    isLoading: false,
    error: null,
  }),
}));
vi.mock('@/lib/hooks/useData', () => ({
  useProjects: () => ({ projects: mocks.projects, isLoading: false, error: null, refresh: vi.fn() }),
  refreshProjects: vi.fn(),
  refreshAllContentNodes: vi.fn(),
  refreshProjectHistory: vi.fn(),
}));
vi.mock('@/client/browser/http', async importOriginal => {
  const actual = await importOriginal<typeof import('@/client/browser/http')>();
  return { ...actual, apiRawRequest: mocks.apiRaw, apiStreamRequest: vi.fn() };
});
vi.mock('@/components/UserMenuPanel', () => ({ default: () => null }));

async function renderShell(layout: AdeSidebarLayoutMode) {
  resetWorkspacePreferencesForTests();
  updateWorkspacePreferences({ workspaceView: 'ade', leftSidebarLayout: layout });
  render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
  return readySidebar();
}

async function readySidebar() {
  const sidebar = screen.getByLabelText('Agent sidebar');
  await waitFor(() => expect(sidebar.querySelector('.ade-sidebar-skeleton')).toBeNull());
  return sidebar;
}

it('uses the grid for fresh and legacy defaults without resetting custom widths', () => {
  resetWorkspacePreferencesForTests();
  expect(getWorkspacePreferences().leftSidebarLayout).toBe('computer_grid');
  expect(hydrateLibraryState('fresh-layout')).toMatchObject({ sidebarWidth: 250, drawer: { width: 360 } });
  resetWorkspacePreferencesForTests();
  localStorage.setItem('puppyone_workspace_preferences_v1', JSON.stringify({ leftSidebarLayout: 'default', adeAllSpaces: true }));
  expect(getWorkspacePreferences().leftSidebarLayout).toBe('computer_grid');
  expect(hydrateLibraryState('legacy-layout').sidebarWidth).toBe(250);
  expect(getWorkspacePreferences()).not.toHaveProperty('adeAllSpaces');
  localStorage.setItem('custom-layout', JSON.stringify({ sidebarWidth: 330, drawerWidth: 560 }));
  expect(hydrateLibraryState('custom-layout')).toMatchObject({ sidebarWidth: 330, drawer: { width: 560 } });
  localStorage.removeItem('custom-layout');
  resetWorkspacePreferencesForTests();
});

it.each(['tree', 'computer_rail', 'computer_grid', 'machine_sections', 'two_line'])(
  'keeps an explicit %s layout and unrelated workspace settings',
  leftSidebarLayout => {
    resetWorkspacePreferencesForTests();
    const saved = { leftSidebarLayout, workspaceView: 'ide', adeLanguage: 'zh', leftSidebarCardMark: 'badge' };
    localStorage.setItem('puppyone_workspace_preferences_v1', JSON.stringify(saved));
    expect(getWorkspacePreferences()).toMatchObject(saved);
    resetWorkspacePreferencesForTests();
  },
);

describe('ADE sidebar layouts follow the desktop', () => {
  beforeEach(() => {
    window.localStorage.clear();
    mocks.apiRaw.mockReset();
    mocks.apiRaw.mockImplementation(async (endpoint: string) => {
      if (endpoint.includes('/api/v1/agent-config?')) return { code: 0, data: [] };
      if (endpoint.includes('/host/sessions')) return [];
      throw Object.assign(new Error('Not Found'), { status: 404 });
    });
    Element.prototype.scrollIntoView = vi.fn();
    vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('keeps a top bar with the hide control above New chat in Tree', async () => {
    const sidebar = await renderShell('tree');
    const top = sidebar.querySelector('.ade-sidebar-top') as HTMLElement;
    expect(within(top).getByRole('button', { name: 'Hide sidebar' })).toBeTruthy();
    expect(within(top).queryByRole('button', { name: 'Search chats' })).toBeNull();
    // New chat is its own row under the bar, never inside it.
    expect(within(top).queryByText('New chat')).toBeNull();
    expect(sidebar.querySelector('.ade-new-chat-wrap .ade-new-chat-btn')).toBeTruthy();
  });

  it('opens chat search from the keyboard and dismisses it with Escape', async () => {
    const sidebar = await renderShell('computer_grid');
    expect(sidebar.querySelector('.ade-sidebar-search-input')).toBeNull();
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true });
    const input = await within(sidebar).findByRole('textbox');
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(sidebar.querySelector('.ade-sidebar-search-input')).toBeNull();
  });

  it('turns only the chevron glyph, which lives in the computer logo slot', async () => {
    const sidebar = await renderShell('tree');
    const heading = sidebar.querySelector('[data-ade-machine-header="proj-alpha"]') as HTMLElement;
    const button = heading.querySelector('.ade-machine-mark-slot .ade-machine-chevron-btn') as HTMLElement;
    expect(button).toBeTruthy();
    // The button carries no rotation state; its glyph does.
    expect(button.getAttribute('data-folded')).toBeNull();
    expect(button.getAttribute('data-open')).toBeNull();
    const glyph = button.querySelector('.ade-machine-chevron-glyph');
    expect(glyph?.getAttribute('data-open')).toMatch(/true|false/);
    // No chevron trails the name while the logo is shown.
    expect(heading.querySelector('.ade-machine-chevron-inline')).toBeNull();
  });

  it('grid: icon-only tiles, the chosen computer named once in its header, no New chat row', async () => {
    const sidebar = await renderShell('computer_grid');
    expect(sidebar.querySelector('.ade-new-chat-btn')).toBeNull();
    const tiles = within(sidebar).getByRole('tablist', { name: 'Computers' });
    const alpha = within(tiles).getByRole('tab', { name: 'Alpha Machine' });
    expect(alpha.getAttribute('aria-selected')).toBe('true');
    expect(alpha.textContent).toBe('');
    expect(within(tiles).getByRole('tab', { name: 'Beta Machine' }).getAttribute('aria-selected')).toBe('false');
    const header = sidebar.querySelector('.ade-chosen-header') as HTMLElement;
    expect(within(header).getByText('Alpha Machine')).toBeTruthy();
    expect(header.querySelector<HTMLElement>('.ade-computer-system')?.style.maskImage).toContain('os-linux.svg');
    const more = within(header).getByRole('button', { name: 'More', expanded: false });
    fireEvent.click(more);
    expect(more.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByRole('menuitem', { name: 'Open screen' }).hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('menuitem', { name: 'Delete computer…' }).hasAttribute('disabled')).toBe(false);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(more.getAttribute('aria-expanded')).toBe('false');
    expect(within(header).getByRole('button', { name: 'New chat' })).toBeTruthy();
    expect(within(header).queryByRole('button', { name: 'Search' })).toBeNull();
    // No collapsible computer heading inside the grid's list.
    expect(sidebar.querySelector('.ade-machine-header')).toBeNull();
  });

  it('rail: the chosen computer keeps New chat without a search button', async () => {
    const sidebar = await renderShell('computer_rail');
    expect(sidebar.querySelector('.ade-new-chat-btn')).toBeNull();
    const top = sidebar.querySelector('.ade-sidebar-top') as HTMLElement;
    expect(within(top).queryByRole('button', { name: 'Search chats' })).toBeNull();
    const rail = sidebar.querySelector('.ade-computer-rail') as HTMLElement;
    expect(within(rail).getAllByRole('tab')).toHaveLength(2);
    const header = sidebar.querySelector('.ade-rail-column .ade-chosen-header') as HTMLElement;
    expect(header.querySelector<HTMLElement>('.ade-computer-system')?.style.maskImage).toContain('os-linux.svg');
    expect(within(header).queryByRole('button', { name: 'Search' })).toBeNull();
    expect(within(header).getByRole('button', { name: 'New chat' })).toBeTruthy();
  });

  it('sections: calm section headings with a hairline between computers', async () => {
    const sidebar = await renderShell('machine_sections');
    expect(sidebar.querySelector('.ade-new-chat-btn')).toBeTruthy();
    const headings = sidebar.querySelectorAll('.ade-machine-header[data-variant="section"]');
    expect(headings).toHaveLength(2);
    expect(sidebar.querySelectorAll('.ade-section-divider')).toHaveLength(1);
    expect(sidebar.querySelector('.ade-guide-machine')).toBeNull();
  });

  it('sections without computer logos put the chevron after the name', async () => {
    resetWorkspacePreferencesForTests();
    updateWorkspacePreferences({
      workspaceView: 'ade',
      leftSidebarLayout: 'two_line',
      leftSidebarHideComputerLogo: true,
    });
    render(<AdeWorkspaceShell initialProjectId="proj-alpha" />);
    const sidebar = await readySidebar();
    const heading = sidebar.querySelector('.ade-machine-header[data-variant="section"]') as HTMLElement;
    expect(heading.querySelector('.ade-machine-mark-slot')).toBeNull();
    expect(heading.querySelector('.ade-machine-chevron-inline .ade-machine-chevron-glyph')).toBeTruthy();
  });
});

describe('web chrome: one 48px band, no title-bar stand-ins', () => {
  beforeEach(() => {
    window.localStorage.clear();
    mocks.apiRaw.mockReset();
    mocks.apiRaw.mockImplementation(async (endpoint: string) => {
      if (endpoint.includes('/api/v1/agent-config?')) return { code: 0, data: [] };
      if (endpoint.includes('/host/sessions')) return [];
      throw Object.assign(new Error('Not Found'), { status: 404 });
    });
    Element.prototype.scrollIntoView = vi.fn();
    vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('the sidebar band leads with the mark; the bench band has no show-sidebar control', async () => {
    const sidebar = await renderShell('computer_grid');
    const top = sidebar.querySelector('.ade-sidebar-top') as HTMLElement;
    expect(top.firstElementChild?.classList.contains('ade-sidebar-brand')).toBe(true);
    expect(within(top).getByText('PuppyOne')).toBeTruthy();
    const buttons = within(top).getAllByRole('button').map(b => b.getAttribute('aria-label'));
    expect(buttons).toEqual(['Hide sidebar']);
    const bench = document.querySelector('.ade-bench-main') as HTMLElement;
    expect(within(bench).queryByRole('button', { name: 'Show sidebar' })).toBeNull();
  });

  it('hiding the sidebar leaves a rail of the same computers, whose mark shows it again', async () => {
    // No route project here: a route's project re-asserts itself over any switch.
    resetWorkspacePreferencesForTests();
    updateWorkspacePreferences({ workspaceView: 'ade', leftSidebarLayout: 'computer_grid' });
    render(<AdeWorkspaceShell initialView="computer" />);
    const sidebar = await readySidebar();
    fireEvent.click(within(sidebar).getByRole('button', { name: 'Hide sidebar' }));

    const rail = screen.getByRole('complementary', { name: 'Collapsed sidebar' });
    expect(within(rail).getByRole('button', { name: 'New chat' })).toBeTruthy();
    const tiles = within(rail).getByRole('tablist', { name: 'Computers' });
    expect(within(tiles).getAllByRole('tab')).toHaveLength(2);
    expect(within(tiles).getByRole('tab', { name: 'Alpha Machine' }).getAttribute('aria-selected')).toBe('true');

    // Switching computers needs no sidebar.
    fireEvent.click(within(tiles).getByRole('tab', { name: 'Beta Machine' }));
    expect(within(tiles).getByRole('tab', { name: 'Beta Machine' }).getAttribute('aria-selected')).toBe('true');

    fireEvent.click(within(rail).getByRole('button', { name: 'Show sidebar' }));
    await waitFor(() => {
      expect(screen.queryByRole('complementary', { name: 'Collapsed sidebar' })).toBeNull();
    });
    expect(screen.getByLabelText('Agent sidebar').getAttribute('aria-hidden')).toBeNull();
  });

  it('keeps tabs first and the collapse mark last, including without a screen grant', async () => {
    await renderShell('computer_grid');
    const header = document.querySelector('.ade-drawer-header') as HTMLElement;
    const chip = header.lastElementChild as HTMLElement;
    expect(chip.getAttribute('aria-label')).toBe('Hide right sidebar');
    expect(chip.title).toContain('Alpha Machine');
    const tabs = within(header).getByRole('navigation');
    expect(header.firstElementChild).toBe(tabs);
    expect(chip.previousElementSibling?.contains(within(header).getByRole('button', { name: 'Computer actions' }))).toBe(true);
    expect(chip.textContent).toBe('');
    expect(chip.title).toContain('Asleep');
    checkDrawerSearch(header);
    expect(within(tabs).getAllByRole('button').map(tab => tab.textContent)).toEqual(['Files']); // This project has no agent.run grant.

    fireEvent.click(chip);
    const bench = document.querySelector('.ade-bench-main .ade-pane-header') as HTMLElement;
    expect(bench.lastElementChild?.getAttribute('aria-label')).toBe('Show right sidebar');
    const sidebar = screen.getByLabelText('Agent sidebar');
    fireEvent.click(within(sidebar).getByRole('button', { name: 'Alpha Machine' }));
    expect(screen.getByRole('button', { name: 'Files', pressed: true })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Screen' })).toBeNull();
  });
});

describe('desktop computer chrome', () => {
  it.each([
    ['linux', 'os-linux'], ['darwin', 'os-apple'], ['win32', 'os-win'],
  ] as const)('uses the desktop %s mark independent of the computer name', (platform, mark) => {
    const { container } = render(<ComputerHeader platform={platform} name="Guest" />);
    expect(container.querySelector<HTMLElement>('.ade-computer-system')?.style.maskImage).toContain(mark + '.svg');
    expect(container.textContent).toBe('Guest');
    expect(container.querySelector('.ade-chosen-header-name strong')?.getAttribute('title')).toBe('Guest');
  });

  it('honors disabled screens and keeps activation separate from navigation', () => {
    const feature = { id: 'screen_stream', installed: false, enabled: false };
    expect(cloudScreenAccess(true, { features: [feature] })).toEqual({ available: true, needsActivation: true });
    expect(cloudScreenAccess(true, { features: [{ ...feature, reason: 'user_disabled' }] }))
      .toEqual({ available: false, needsActivation: false });
    expect(cloudScreenAccess(false, { features: [feature] }).available).toBe(false);
  });

  it.each([true, false])('keeps one expand action in the header and exit on the expanded surface (personal %s)', personal => {
    const slot = document.createElement('div');
    const toggle = vi.fn();
    const button = (ready: boolean, expanded: boolean) => <DrawerActionTarget.Provider value={slot}>
      <ScreenSizeButton personal={personal} ready={ready} expanded={expanded} onToggle={toggle} label="Size" />
    </DrawerActionTarget.Provider>;
    const view = render(button(false, false));
    expect(slot.childElementCount).toBe(0);
    view.rerender(button(true, false));
    fireEvent.click(within(slot).getByRole('button', { name: 'Size' }));
    expect(toggle).toHaveBeenCalledOnce();
    expect(view.container.childElementCount).toBe(0);
    view.rerender(button(true, true));
    expect(slot.childElementCount).toBe(0);
    expect(within(view.container).getByRole('button', { name: 'Size' })).toBeTruthy();
  });
});

function checkDrawerSearch(header: HTMLElement) {
  const search = within(header).getByRole('button', { name: 'Search files', pressed: false });
  expect(screen.getAllByRole('button', { name: 'Search files' })).toHaveLength(1);
  fireEvent.click(search);
  const input = document.querySelector('.ade-subbar-search-input')!;
  expect(document.activeElement).toBe(input);
  expect(search.getAttribute('aria-pressed')).toBe('true');
  fireEvent.keyDown(input, { key: 'Escape' });
  expect(document.querySelector('.ade-subbar-search-input')).toBeNull();
}

describe('two-line row time', () => {
  const t = (key: Parameters<typeof translateAde>[1], params?: Record<string, string | number>) =>
    translateAde('en', key, params);
  const now = Date.parse('2026-12-09T12:00:00Z');

  it('reads like the desktop: now, minutes, hours, yesterday, days, then a date', () => {
    expect(compactTime(now - 20_000, 'en', t, now)).toBe('Now');
    expect(compactTime(now - 5 * 60_000, 'en', t, now)).toBe('5m ago');
    expect(compactTime(now - 3 * 3_600_000, 'en', t, now)).toBe('3h ago');
    expect(compactTime(now - 26 * 3_600_000, 'en', t, now)).toBe('Yesterday');
    expect(compactTime(now - 3 * 86_400_000, 'en', t, now)).toBe('3d ago');
    expect(compactTime(Date.parse('2026-11-02T12:00:00Z'), 'en', t, now)).toBe('Nov 2');
    expect(compactTime(now - 3 * 3_600_000, 'zh', (k, p) => translateAde('zh', k, p), now)).toBe('3小时前');
  });
});
