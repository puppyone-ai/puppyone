'use client';

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import type { PersonalHost } from '../store/personalHosts';
import { PersonalNavigation, usePersonal, type Drawer, type HostWorkspace } from './navigation';
import { type Caller, enroll, knownCaller } from './identity';
import { connectHost, type HostConnection } from './connection';
import { type Chat, type Directory, readDirectory } from './directory';
import { PersonalChat } from './PersonalChat';
import { PersonalDrawerToggle } from './PersonalDrawer';
import { historyFor, IdleLinks } from './hostResources';
import { warmChat } from './useHostRuns';
import { useHostProviders } from './useHostProviders';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import { HostSkeleton } from './HostSkeleton';
import './personal.css';

type Props = { children: ReactNode };

const scopeKey = (owner: string, device: string, registration: string, folder?: string) =>
  [owner, device, registration, folder].join('/');

function remembered(owner: string | null) {
  try { return owner ? localStorage.getItem('puppyone.ade.host.' + owner) : null; }
  catch { return null; }
}

// Never manufacture a cloud project for a physical device. Cloud deep links,
// explicit Home navigation and a visible cloud chat take precedence over restore.
export function PersonalRouter({ children }: Props) {
  const { machineRows, userId, homeState, home, goHome, personalHostsLoading, libraryState } = useAdeRuntime();
  const hosts = useMemo(() => machineRows.flatMap(row => row.kind === 'personal' ? [row.host] : []), [machineRows]);
  const [idle] = useState(() => new IdleLinks());
  useEffect(() => {
    const allowed = userId ? hosts.flatMap(host => host.status !== 'online' ? []
      : host.folders.map(folder => scopeKey(userId, host.deviceId, host.registrationId, folder.id))) : [];
    idle.retain(new Set(allowed));
  }, [userId, hosts, idle]);
  useEffect(() => () => idle.retain(new Set()), [idle]);
  const [choice, setChoice] = useState<{ owner: string | null; id: string | null }>();
  const clear = () => setChoice({ owner: userId, id: null });
  const open = (host: PersonalHost) => {
    if (!goHome()) return;
    home.backToGrid();
    home.closeChat();
    setChoice({ owner: userId, id: host.deviceId });
  };
  const preferred = choice?.owner === userId ? choice.id : remembered(userId);
  const onHome = homeState.view === 'home' && !homeState.chat && !homeState.detail && !homeState.focusedProjectId;
  const explicitHome = choice?.owner === userId && choice.id === null;
  const selected = hosts.find(item => item.deviceId === preferred)
    ?? hosts.find(item => item.status === 'online') ?? hosts[0];
  const target = userId && onHome && !explicitHome ? selected : undefined;
  // Never flash a different computer's dashboard while restoring a Host.
  if (onHome && preferred && personalHostsLoading) {
    return <div className="ade-shell" data-workspace-view="ade" aria-busy="true">
      {!libraryState.sidebarCollapsed && <aside className="ade-sidebar"
        style={{ width: libraryState.sidebarWidth, maxWidth: '40vw' }}><AdeSidebarSkeleton /></aside>}
      <div className="ade-pane"><HostSkeleton kind="chat" /></div>
    </div>;
  }
  return (
    <PersonalNavigation.Provider value={{ open, clear }}>
      {target && userId ? (
        <ActiveHost idle={idle} key={[userId, target.deviceId, target.registrationId].join('/')} host={target} owner={userId}>
          {children}
        </ActiveHost>
      ) : children}
    </PersonalNavigation.Provider>
  );
}

function failure(reason: unknown): AdeMessageKey {
  if (!(reason instanceof Error)) return 'device.failed';
  if (reason.message === 'device_clock_skew') return 'device.clock';
  if (reason.name === 'NotSupportedError' || reason.message === 'unsupported') return 'device.unsupported';
  if (/revoked|proof|not_allowed|client_unavailable/.test(reason.message)) return 'device.denied';
  return 'device.failed';
}

function useConnection(idle: IdleLinks, owner: string, host: PersonalHost, folderId?: string) {
  const [link, set] = useState<Pick<HostWorkspace, 'caller' | 'client' | 'error' | 'reconnecting'>>({});
  const [attempt, retry] = useState(0);
  const { status, registrationId } = host;
  useEffect(() => {
    if (status !== 'online') return;
    let active = true;
    const key = scopeKey(owner, host.deviceId, registrationId, folderId);
    const previous = idle.take(key);
    const controller = previous?.controller ?? new AbortController();
    let established: Pick<NonNullable<typeof previous>, 'caller' | 'client' | 'controller'> | undefined = previous;
    const { signal } = controller;
    set(prev => prev.client ? { ...prev, reconnecting: true } : {});
    const start = async () => {
      if (!window.isSecureContext || !crypto.subtle || !window.indexedDB) throw new Error('unsupported');
      const caller = previous?.caller ?? await knownCaller(owner) ?? await enroll(owner, signal);
      if (!active) return;
      set(prev => ({ ...prev, caller }));
      if (!folderId) return;
      const client = previous?.client ?? await connectHost(caller, registrationId, folderId, controller);
      if (!active || signal.aborted) throw new Error('disconnected');
      established = { caller, client, controller };
      set({ caller, client });
      // Reopen a dropped transport once. Keep the transcript and draft mounted
      // during recovery. Failed handshakes and denied access never loop.
      signal.addEventListener('abort', lost, { once: true });
    };
    const lost = () => { if (active) retry(n => n + 1); };
    void start().catch(reason => {
      if (active) set(prev => ({ caller: prev.caller, error: failure(reason) }));
    });
    return () => {
      active = false;
      signal.removeEventListener('abort', lost);
      if (established) idle.release(key, established);
      else controller.abort();
    };
  }, [owner, host.deviceId, registrationId, folderId, status, attempt, idle]);
  return { ...link, reconnect: () => retry(n => n + 1) };
}

function useHistory(key: string, client?: HostConnection) {
  const [drafts] = useState(() => new Map<string, string>());
  const [directory, show] = useState<Directory>();
  const [selected, select] = useState<Chat>();
  const [listError, fail] = useState(false);
  const [revision, reload] = useState(0);
  const refresh = useCallback(() => reload(n => n + 1), []);
  useEffect(() => {
    if (!client) return;
    let live = true;
    fail(false);
    const reads = historyFor(client).directory;
    let restored: string | null = null;
    try { restored = sessionStorage.getItem(key); } catch { /* Storage optional. */ }
    // Both reads use the newly authenticated, folder-scoped channel.
    // The directory still decides whether this session may be displayed.
    if (!revision && restored) warmChat(client, restored);
    const apply = (data: Directory) => {
      if (!live) return;
      show(data);
      select(current => {
        if (current && !current.id) return current;
        return data.sessions.find(chat => chat.id === (current?.id ?? restored)) ?? data.sessions[0] ?? { id: '' };
      });
    };
    const saved = reads.peek(key);
    if (saved && !revision) apply(saved);
    void reads.read(key, () => readDirectory(client), revision > 0)
      .then(apply, () => { if (live) fail(true); });
    return () => { live = false; };
  }, [client, revision, key]);
  useEffect(() => {
    if (!selected?.id) return;
    try { sessionStorage.setItem(key, selected.id); } catch { /* Storage optional. */ }
  }, [key, selected?.id]);
  const catalog = useHostProviders(client, selected);
  return { directory, drafts, ...catalog, selected, select, refresh, listError };
}

function ActiveHost({ idle, owner, host, children }: Props & { idle: IdleLinks; owner: string; host: PersonalHost }) {
  const [folderId, chooseFolder] = useState('');
  const [drawer, reveal] = useState<Drawer>(null);
  const folder = host.folders.find(item => item.id === folderId)
    ?? host.folders.find(item => item.home) ?? host.folders[0];
  useEffect(() => {
    try { localStorage.setItem('puppyone.ade.host.' + owner, host.deviceId); } catch { /* Storage optional. */ }
  }, [owner, host.deviceId]);
  return (
    <FolderScope idle={idle} key={[folder?.id, host.status].join('/')} owner={owner} host={host}
      folder={folder} chooseFolder={chooseFolder} drawer={drawer} reveal={reveal}>{children}</FolderScope>
  );
}

function FolderScope({ idle, owner, host, folder, chooseFolder, drawer, reveal, children }: Props &
  Pick<HostWorkspace, 'host' | 'folder' | 'chooseFolder' | 'drawer' | 'reveal'> & { owner: string; idle: IdleLinks }) {
  const parent = usePersonal();
  const link = useConnection(idle, owner, host, folder?.id);
  const history = useHistory(['puppyone.ade.chat', owner, host.deviceId, host.registrationId, folder?.id].join('/'), link.client);
  const active = { host, folder, chooseFolder, ...link, ...history, drawer, reveal };
  return <PersonalNavigation.Provider value={{ ...parent, active }}>{children}</PersonalNavigation.Provider>;
}

export function PersonalBench({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { refreshMachines } = useAdeRuntime();
  const { host, error, folder, client, selected, drawer, reveal, listError } = workspace;
  const online = host.status === 'online';
  const message = !online ? host.status : undefined;
  let notice: AdeMessageKey | undefined;
  if (message) notice = `device.${message}`;
  else if (error) notice = error;
  else if (!folder) notice = 'device.empty';
  else if (listError) notice = 'device.readError';
  const retry = () => {
    if (!online) void refreshMachines();
    else if (listError && client) workspace.refresh();
    else workspace.reconnect();
  };
  const toggle = !drawer && <PersonalDrawerToggle host={host} onClick={() => reveal('files')} />;
  return <div className="po-host-bench" data-drawer={drawer || undefined}>
    <div className="ade-pane" data-focused="true">
      {selected && (client || (!selected.id && !notice)) ? <PersonalChat workspace={workspace} client={client} selected={selected} trailing={toggle} /> : (
        <>
          <header className="ade-pane-header"><div className="ade-pane-header-spacer" />{online && toggle}</header>
          {!notice ? <HostSkeleton kind="chat" /> : <div className="personal-center" role="status">
            {t(notice)}
            {notice && <button className="ade-row-icon-btn" onClick={retry}>{t('device.again')}</button>}
          </div>}
        </>
      )}
    </div>
  </div>;
}
