'use client';

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { useComputerEntry } from '../store/useComputerEntry';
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
import { StartupSidebar, useCloudIcons } from './StartupSidebar';
import { HostSkeleton } from './HostSkeleton';
import { HostNotice } from './HostNotice';
import './personal.css';

type Props = { children: ReactNode };

const scopeKey = (owner: string, device: string, registration: string, folder?: string) =>
  [owner, device, registration, folder].join('/');

// Never manufacture a cloud project for a physical device. Cloud deep links,
// explicit Home navigation and a visible cloud chat take precedence over restore.
export function PersonalRouter({ children }: Props) {
  const { machineRows, userId } = useAdeRuntime();
  const { cloud, unavailableCloud } = useCloudIcons();
  const hosts = useMemo(() => machineRows.flatMap(row => row.kind === 'personal' ? [row.host] : []), [machineRows]);
  const [idle] = useState(() => new IdleLinks());
  useEffect(() => {
    const allowed = userId ? hosts.flatMap(host => host.status !== 'online' ? []
      : host.folders.map(folder => scopeKey(userId, host.deviceId, host.registrationId, folder.id))) : [];
    idle.retain(new Set(allowed));
  }, [userId, hosts, idle]);
  useEffect(() => () => idle.retain(new Set()), [idle]);
  const { open, clear, target, waiting, preferred, choose } = useComputerEntry(hosts);
  const content = waiting ? (
    <div className="ade-shell" data-workspace-view="ade" aria-busy="true">
      <StartupSidebar hosts={hosts} cloud={cloud} preferred={preferred} choose={choose} />
      <div className="ade-pane"><HostSkeleton kind="chat" /></div>
    </div>
  ) : children;
  return (
    <PersonalNavigation.Provider value={{ open, clear, unavailableCloud }}>
      {target && userId ? (
        <ActiveHost idle={idle} key={[userId, target.deviceId, target.registrationId].join('/')} host={target} owner={userId}>
          {content}
        </ActiveHost>
      ) : content}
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

function interruptedHandshake(reason: unknown) {
  return reason instanceof Error && (reason.name === 'AbortError' || reason.name === 'TimeoutError'
    || reason.message === 'disconnected' || reason.message === 'timeout');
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
    let retryTimer: number | undefined;
    void start().catch(reason => {
      if (!active) return;
      if (attempt === 0 && interruptedHandshake(reason)) {
        retryTimer = window.setTimeout(lost, 1000);
        return;
      }
      set(prev => ({ caller: prev.caller, error: failure(reason) }));
    });
    return () => {
      active = false;
      window.clearTimeout(retryTimer);
      signal.removeEventListener('abort', lost);
      if (established) idle.release(key, established);
      else controller.abort();
    };
  }, [owner, host.deviceId, registrationId, folderId, status, attempt, idle]);
  return { ...link, reconnect: () => retry(n => n + 1) };
}

function useHistory(key: string, remember: (sessions: Chat[]) => void, client?: HostConnection) {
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
      remember(data.sessions);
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
  }, [client, revision, key, remember]);
  useEffect(() => {
    if (!selected?.id) return;
    try { sessionStorage.setItem(key, selected.id); } catch { /* Storage optional. */ }
  }, [key, selected?.id]);
  const catalog = useHostProviders(client, selected);
  return { directory, ...catalog, selected, select, refresh, listError };
}

function ActiveHost({ idle, owner, host, children }: Props & { idle: IdleLinks; owner: string; host: PersonalHost }) {
  const [folderId, chooseFolder] = useState('');
  const [drawer, reveal] = useState<Drawer>(null);
  const folder = host.folders.find(item => item.id === folderId)
    ?? host.folders.find(item => item.home) ?? host.folders[0];
  // A presence drop may preserve local UI state only while this account,
  // registration and folder still have the same active agent grant.
  const scope = folder?.agent && (host.status === 'online' || host.status === 'offline') ? 'agent' : host.status;
  return (
    <FolderScope idle={idle} key={[folder?.id, scope].join('/')} owner={owner} host={host}
      folder={folder} chooseFolder={chooseFolder} drawer={drawer} reveal={reveal}>{children}</FolderScope>
  );
}

type FolderProps = Props & Pick<HostWorkspace, 'host' | 'folder' | 'chooseFolder' | 'drawer' | 'reveal'>
  & { owner: string; idle: IdleLinks };

function FolderScope(props: FolderProps) {
  const [drafts] = useState(() => new Map<string, string>());
  const [sessions, remember] = useState<Chat[]>();
  // The connection, transcript and file previews never outlive a status change.
  return <HostLink key={props.host.status} {...props} drafts={drafts} sessions={sessions} remember={remember} />;
}

function HostLink({ idle, owner, host, folder, chooseFolder, drawer, reveal, drafts, sessions, remember, children }:
  FolderProps & { drafts: Map<string, string>; sessions?: Chat[]; remember: (sessions: Chat[]) => void }) {
  const parent = usePersonal();
  const link = useConnection(idle, owner, host, folder?.id);
  const key = ['puppyone.ade.chat', owner, host.deviceId, host.registrationId, folder?.id].join('/');
  const history = useHistory(key, remember, link.client);
  const offlineSessions = host.status === 'offline' && folder?.agent ? sessions : undefined;
  const active = { host, folder, chooseFolder, ...link, ...history, drawer, reveal, drafts, offlineSessions };
  return <PersonalNavigation.Provider value={{ ...parent, active }}>{children}</PersonalNavigation.Provider>;
}

function BenchNotice({ workspace, notice, retry }: {
  workspace: HostWorkspace; notice?: AdeMessageKey; retry: () => void;
}) {
  const { t } = useAdeI18n();
  if (workspace.host.status === 'offline') return <HostNotice host={workspace.host} />;
  if (!notice) return <HostSkeleton kind="chat" />;
  if (workspace.error) return <HostNotice host={workspace.host} reason={notice} retry={retry} />;
  return <div className="personal-center" role="status">
    {t(notice)}
    <button className="ade-row-icon-btn" onClick={retry}>{t('device.again')}</button>
  </div>;
}

export function PersonalBench({ workspace }: { workspace: HostWorkspace }) {
  const { refreshMachines, personalHostsFailed } = useAdeRuntime();
  const { host, error, folder, client, selected, drawer, reveal, listError } = workspace;
  const online = host.status === 'online';
  const loading = host.status === 'loading';
  let notice: AdeMessageKey | undefined;
  if (loading) notice = personalHostsFailed ? 'device.loadFailed' : undefined;
  else if (host.status === 'paused') notice = 'device.paused';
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
      {online && selected && (client || (!selected.id && !notice)) ? <PersonalChat workspace={workspace} client={client} selected={selected} trailing={toggle} /> : (
        <>
          <header className="ade-pane-header"><div className="ade-pane-header-spacer" />{(online || host.status === 'offline') && toggle}</header>
          <BenchNotice workspace={workspace} notice={notice} retry={retry} />
        </>
      )}
    </div>
  </div>;
}
