'use client';

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { useComputerEntry } from '../store/useComputerEntry';
import type { PersonalComputerRow } from '@/client/application/computers';
import { PersonalNavigation, usePersonal, type Drawer, type PersonalWorkspaceState } from './navigation';
import { type Caller, enroll, knownCaller } from '@/client/application/personal/session';
import { openFolderSession, type PersonalSession } from '@/client/application/personal/session';
import { type Chat, type Directory, readDirectory } from '@/client/application/personal/directory';
import { ChatPane } from '../bench/ChatPane';
import { PersonalChat } from './PersonalChat';
import { PersonalDrawerToggle } from './PersonalDrawer';
import { historyFor, IdleLinks } from '@/client/application/personal/resources';
import { warmChat } from './usePersonalRuns';
import { usePersonalProviders } from './usePersonalProviders';
import { StartupSidebar, useCloudIcons } from './StartupSidebar';
import { PersonalSkeleton } from './PersonalSkeleton';
import { PersonalNotice } from './PersonalNotice';
import './personal.css';

type Props = { children: ReactNode };

// A connection belongs to one registration and the exact grant set at open.
function grantKey(folder?: PersonalComputerRow['folders'][number]) {
  return folder && JSON.stringify([folder.id, folder.agent, folder.writable, folder.terminal, folder.home]);
}

const scopeKey = (owner: string, device: string, registration: string, folder?: string) =>
  [owner, device, registration, folder].join('/');

// Never manufacture a cloud project for a physical device. Cloud deep links,
// explicit Home navigation and a visible cloud chat take precedence over restore.
export function PersonalRouter({ children }: Props) {
  const { machineRows, userId } = useAdeRuntime();
  const { cloud, unavailableCloud } = useCloudIcons();
  const personalComputers = useMemo(() => machineRows.flatMap(row => row.kind === 'personal' ? [row.computer] : []), [machineRows]);
  const [idle] = useState(() => new IdleLinks());
  useEffect(() => {
    const allowed = userId ? personalComputers.flatMap(computer => computer.status !== 'online' ? []
      : computer.folders.map(folder => scopeKey(userId, computer.deviceId, computer.registrationId, grantKey(folder)))) : [];
    idle.retain(new Set(allowed));
  }, [userId, personalComputers, idle]);
  useEffect(() => () => idle.retain(new Set()), [idle]);
  const { open, clear, target, waiting, preferred, choose } = useComputerEntry(personalComputers);
  const content = waiting ? (
    <div className="ade-shell" data-workspace-view="ade" aria-busy="true">
      <StartupSidebar personalComputers={personalComputers} cloud={cloud} preferred={preferred} choose={choose} />
      <div className="ade-pane"><PersonalSkeleton kind="chat" /></div>
    </div>
  ) : children;
  return (
    <PersonalNavigation.Provider value={{ open, clear, unavailableCloud }}>
      {target && userId ? (
        <ActiveComputer idle={idle} key={[userId, target.deviceId, target.registrationId].join('/')} computer={target} owner={userId}>
          {content}
        </ActiveComputer>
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

function useConnection(idle: IdleLinks, owner: string, computer: PersonalComputerRow, folder?: PersonalComputerRow['folders'][number]) {
  const [link, set] = useState<Pick<PersonalWorkspaceState, 'caller' | 'client' | 'error' | 'reconnecting'>>({});
  const [attempt, retry] = useState(0);
  const { status, registrationId } = computer;
  const folderId = folder?.id;
  const grant = grantKey(folder);
  // A failed directory poll has no authority over a live, separately authenticated
  // SSH session. Do not dial (or redial) using a stale registration.
  const canKeep = status === 'online' || (computer.catalogStale && !!link.client && !link.reconnecting);
  useEffect(() => {
    if (!canKeep) return;
    let active = true;
    const key = scopeKey(owner, computer.deviceId, registrationId, grant);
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
      const client = previous?.client ?? await openFolderSession(caller, registrationId, folderId, controller);
      if (!active || signal.aborted) throw new Error('disconnected');
      established = { caller, client, controller };
      set({ caller, client });
      // Reopen a dropped transport once. Keep the transcript and draft mounted
      // during recovery. Failed handshakes and denied access never loop.
      signal.addEventListener('abort', lost, { once: true });
    };
    const lost = () => {
      if (active) {
        set(prev => ({ ...prev, reconnecting: true }));
        retry(n => n + 1);
      }
    };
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
    // The live lease survives missed polls. Only a confirmed status change
    // or channel loss retires it.
  }, [owner, computer.deviceId, registrationId, folderId, grant, canKeep, attempt, idle]);
  return { ...link, reconnect: () => { if (status === 'online') retry(n => n + 1); } };
}

function useHistory(key: string, remember: (sessions: Chat[]) => void, client?: PersonalSession) {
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
  const catalog = usePersonalProviders(client, selected);
  return { directory, ...catalog, selected, select, refresh, listError };
}

function ActiveComputer({ idle, owner, computer, children }: Props & { idle: IdleLinks; owner: string; computer: PersonalComputerRow }) {
  const [folderId, chooseFolder] = useState('');
  const [drawer, reveal] = useState<Drawer>(null);
  const folder = computer.folders.find(item => item.id === folderId)
    ?? computer.folders.find(item => item.home) ?? computer.folders[0];
  // A presence drop may preserve local UI state only while this account,
  // registration and folder still have the same active agent grant.
  const confirmed = computer.catalogStale ? 'online' : computer.status;
  const scope = folder?.agent && (confirmed === 'online' || confirmed === 'offline') ? 'agent' : confirmed;
  return (
    <FolderScope idle={idle} key={[grantKey(folder), scope].join('/')} owner={owner} computer={computer}
      folder={folder} chooseFolder={chooseFolder} drawer={drawer} reveal={reveal}>{children}</FolderScope>
  );
}

type FolderProps = Props & Pick<PersonalWorkspaceState, 'computer' | 'folder' | 'chooseFolder' | 'drawer' | 'reveal'>
  & { owner: string; idle: IdleLinks };

function FolderScope(props: FolderProps) {
  const [drafts] = useState(() => new Map<string, string>());
  const [sessions, remember] = useState<Chat[]>();
  // A confirmed offline or paused response retires the entire view immediately.
  const status = props.computer.catalogStale ? 'online' : props.computer.status;
  return <SessionLink key={status} {...props} drafts={drafts} sessions={sessions} remember={remember} />;
}

function SessionLink({ idle, owner, computer, folder, chooseFolder, drawer, reveal, drafts, sessions, remember, children }:
  FolderProps & { drafts: Map<string, string>; sessions?: Chat[]; remember: (sessions: Chat[]) => void }) {
  const parent = usePersonal();
  const link = useConnection(idle, owner, computer, folder);
  const key = ['puppyone.ade.chat', owner, computer.deviceId, computer.registrationId, folder?.id].join('/');
  const history = useHistory(key, remember, link.client);
  const offlineSessions = computer.status === 'offline' && folder?.agent ? sessions : undefined;
  const continuing = computer.catalogStale && link.client && !link.reconnecting;
  const current = continuing ? { ...computer, status: 'online' as const, screenDisabled: true } : computer;
  const active = { computer: current, folder, chooseFolder, ...link, ...history, drawer, reveal, drafts, offlineSessions };
  return <PersonalNavigation.Provider value={{ ...parent, active }}>{children}</PersonalNavigation.Provider>;
}

function BenchNotice({ workspace, notice, retry }: {
  workspace: PersonalWorkspaceState; notice?: AdeMessageKey; retry: () => void;
}) {
  const { t } = useAdeI18n();
  if (workspace.computer.status === 'offline') return <PersonalNotice computer={workspace.computer} />;
  if (!notice) return <PersonalSkeleton kind="chat" />;
  if (workspace.error) return <PersonalNotice computer={workspace.computer} reason={notice} retry={retry} />;
  return <div className="personal-center" role="status">
    {t(notice)}
    <button className="ade-row-icon-btn" onClick={retry}>{t('device.again')}</button>
  </div>;
}

export function PersonalPane({ workspace }: { workspace: PersonalWorkspaceState }) {
  const { refreshMachines, personalComputersFailed } = useAdeRuntime();
  const { computer, error, folder, client, selected, drawer, reveal, listError } = workspace;
  const online = computer.status === 'online';
  const loading = computer.status === 'loading';
  let notice: AdeMessageKey | undefined;
  if (loading) notice = personalComputersFailed ? 'device.loadFailed' : undefined;
  else if (computer.status === 'paused') notice = 'device.paused';
  else if (error) notice = error;
  else if (!folder) notice = 'device.empty';
  else if (listError) notice = 'device.readError';
  const retry = () => {
    if (!online) void refreshMachines();
    else if (listError && client) workspace.refresh();
    else workspace.reconnect();
  };
  const toggle = !drawer && <PersonalDrawerToggle computer={computer} onClick={() => reveal('files')} />;
  if (online && selected && (client || (!selected.id && !notice))) {
    return <PersonalChat workspace={workspace} client={client} selected={selected} trailing={toggle} />;
  }
  return <ChatPane header={{ trailing: (online || computer.status === 'offline') && toggle }}>
    <BenchNotice workspace={workspace} notice={notice} retry={retry} />
  </ChatPane>;
}
