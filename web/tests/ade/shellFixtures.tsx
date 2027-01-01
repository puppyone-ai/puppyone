import { afterEach, beforeEach, vi } from 'vitest';
import { resetWorkspacePreferencesForTests, setLeftSidebarLayout } from '@/lib/workspacePreferences';

const mocks = vi.hoisted(() => ({
  apiRaw: vi.fn(),
  apiStream: vi.fn(),
  deleteProject: vi.fn(),
  userId: 'user-1',
  currentOrgId: 'org-1',
  publishedListDir: vi.fn(),
  publishedReadFile: vi.fn(),
  projectsLoading: false,
  teamWorkspace: false,
  projectsError: null as { status: number } | null,
  projects: [
    {
      id: 'proj-alpha',
      org_id: 'org-1',
      name: 'Alpha Machine',
      description: 'Test cloud computer',
      visibility: 'private',
      updated_at: '2026-12-05T10:00:00Z',
      capabilities: ['project.read', 'content.write', 'agent.run', 'project.settings.manage', 'project.delete'],
    },
  ],
}));

vi.mock('next-themes', () => ({ useTheme: () => ({ resolvedTheme: 'light', setTheme: vi.fn() }) }));
vi.mock('@/contexts/AccountProvider', () => ({
  useAuth: () => ({
    session: { revision: 1, user: { id: mocks.userId, email: 'dev@puppyone.ai', user_metadata: { name: 'Dev' } } },
    userId: mocks.userId,
    isAuthReady: true,
  }),
}));
vi.mock('@/contexts/OrganizationContext', () => ({
  useOrganization: () => ({
    orgs: mocks.teamWorkspace ? [
      { id: 'org-1', name: 'Design', type: 'team', member_count: 3 },
      { id: 'org-2', name: 'Second', type: 'personal', member_count: 1 },
    ] : [{ id: 'org-1', name: 'Personal', type: 'personal', member_count: 1 }],
    currentOrg: { id: mocks.currentOrgId, name: 'Personal', type: 'personal', member_count: 1 },
    switchOrg: vi.fn(),
    refreshOrgs: vi.fn(),
    isLoading: false,
    error: null,
  }),
}));
vi.mock('@/lib/hooks/useData', () => ({
  useProjects: () => ({
    projects: mocks.projectsError ? [] : mocks.projects,
    isLoading: mocks.projectsLoading,
    error: mocks.projectsError,
    refresh: vi.fn(),
  }),
  refreshProjects: vi.fn(),
  refreshAllContentNodes: vi.fn(),
  refreshProjectHistory: vi.fn(),
}));
vi.mock('@/client/browser/http', async importOriginal => {
  const actual = await importOriginal<typeof import('@/client/browser/http')>();
  return {
    ...actual,
    apiRawRequest: mocks.apiRaw,
    apiStreamRequest: mocks.apiStream,
  };
});
vi.mock('@/client/application/projects/catalog', async importOriginal => ({
  ...(await importOriginal<typeof import('@/client/application/projects/catalog')>()),
  deleteProject: mocks.deleteProject,
}));
vi.mock('@/client/application/repository/published', async importOriginal => {
  const actual = await importOriginal<typeof import('@/client/application/repository/published')>();
  return {
    ...actual,
    listDir: (...args: unknown[]) => mocks.publishedListDir(...args),
    readFile: (...args: unknown[]) => mocks.publishedReadFile(...args),
  };
});
// jsdom has no canvas; the banner is decorative, not part of the interaction under test.
vi.mock('@/features/ade/livery/LiveryBanner', () => ({ LiveryBanner: () => null }));
vi.mock('@/components/UserMenuPanel', () => ({
  default: () => null,
}));

const host = vi.hoisted(() => ({
  enroll: vi.fn(), connect: vi.fn(), chat: vi.fn(), files: vi.fn(),
}));
vi.mock('@/client/cloud_access/computerIdentity', () => ({ knownCaller: async () => null, enroll: host.enroll }));
vi.mock('@/client/server_access/personal/connection', () => ({ connectServer: host.connect }));

function mockPersonalComputers() {
  host.connect.mockClear();
  host.chat.mockClear();
  vi.stubGlobal('isSecureContext', true);
  vi.stubGlobal('indexedDB', {});
  // The shared directory creates admission IDs through Web Crypto in WASM.
  // Spreading jsdom's Crypto instance drops its prototype methods.
  vi.stubGlobal('crypto', {
    ...crypto, subtle: {},
    randomUUID: crypto.randomUUID.bind(crypto),
    getRandomValues: crypto.getRandomValues.bind(crypto),
  });
  const id = 'a0000000-0000-4000-8000-000000000001';
  const offline = 'a0000000-0000-4000-8000-000000000002';
  setLeftSidebarLayout('computer_grid');
  mocks.apiRaw.mockImplementation(async (path: string) => path === '/api/v1/hosts' ? { devices: [{
    id: offline, name: 'Mac', platform: 'darwin', state: 'active', online: false, folders: [],
  }, {
    id, name: 'Ding', platform: 'win32', state: 'active', online: true,
    folders: [{ id, name: 'Notes', state: 'active', capabilities: ['folder.read'] }],
  }] } : []);
  host.files.mockClear();
  host.enroll.mockResolvedValue({ clientId: 'web' });
  host.connect.mockResolvedValue({ chat: host.chat, files: host.files });
  host.files.mockImplementation(async ({ action, path }) => {
    if (action === 'read' && path === 'Guide/Intro.md') return { content_base64: btoa('# Personal document') };
    if (path === 'Guide') return { entries: [{ kind: 'file', name: 'Intro.md', size: 20 }] };
    return { entries: [
      { kind: 'file', name: 'README.md', size: 20 },
      { kind: 'directory', name: 'Guide', size: 0 },
      { kind: 'file', name: '.hidden', size: 8 },
    ] };
  });
  host.chat.mockImplementation(async ({ op, session_id }: { op: string; session_id?: string }) => {
    if (op === 'project_directory') return { next: 0, directory: {
      revision: 'v1', projects: [{ id: 'p', name: 'Chats' }],
      sessions: [
        { id: 's', title: 'Steam', providerId: 'antigravity', projectId: 'p' },
        { id: 'other', title: 'Older chat', providerId: 'puppyone', projectId: 'p' },
      ],
    } };
    if (op === 'capabilities') return { capabilities: { providers: [
      { id: 'antigravity', displayName: 'Antigravity', modes: ['approval:default', 'approval:on-request'],
        modelInfos: [
          { id: 'quick' },
          { id: 'neon', isDefault: true, reasoningEfforts: ['low', 'high'], defaultReasoningEffort: 'high' },
        ] },
      { id: 'puppyone', displayName: 'Built-in Agent', iconKey: 'built-in-agent' },
    ] } };
    if (op === 'get_runs') return { runs: [{
      id: 'r', sessionId: session_id, requestId: 'key', state: 'succeeded', prompt: 'Existing question', assistantText: 'Existing response',
    }] };
    throw new Error(op);
  });
  return id;
}

beforeEach(() => {
  window.localStorage.clear();
  window.sessionStorage.clear();
  resetWorkspacePreferencesForTests();
  mocks.apiRaw.mockReset();
  mocks.userId = 'user-1';
  mocks.currentOrgId = 'org-1';
  mocks.projectsLoading = false;
  mocks.projectsError = null;
  mocks.teamWorkspace = false;
  mocks.apiStream.mockReset();
  mocks.deleteProject.mockReset();
  mocks.publishedListDir.mockReset();
  mocks.publishedReadFile.mockReset();
  Element.prototype.scrollIntoView = vi.fn();
  Element.prototype.scrollTo = vi.fn();
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

export { mocks, host, mockPersonalComputers };
