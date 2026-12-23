'use client';

import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { Folder, Laptop, X } from 'lucide-react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import type { PersonalHost } from '../store/personalHosts';
import { PersonalNavigation, usePersonal, type Drawer, type HostWorkspace } from './navigation';
import { type Caller, enroll, knownCaller } from './identity';
import { connectHost, type HostConnection } from './connection';
import { type Chat, type Directory, type Provider, readDirectory } from './directory';
import { PersonalChat } from './PersonalChat';
import { PersonalFiles } from './PersonalFiles';
import { PersonalScreen } from './PersonalScreen';
import './personal.css';

type Props = { children: ReactNode };

function remembered(owner: string | null) {
  try { return owner ? localStorage.getItem('puppyone.ade.host.' + owner) : null; }
  catch { return null; }
}

// Never manufacture a cloud project for a physical device. Cloud deep links,
// explicit Home navigation and a visible cloud chat take precedence over restore.
export function PersonalRouter({ children }: Props) {
  const { machineRows, userId, homeState, home, goHome } = useAdeRuntime();
  const hosts = machineRows.flatMap(row => row.kind === 'personal' ? [row.host] : []);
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
  return (
    <PersonalNavigation.Provider value={{ open, clear }}>
      {target && userId ? (
        <ActiveHost key={[userId, target.deviceId, target.registrationId].join('/')} host={target} owner={userId}>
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

function useConnection(owner: string, host: PersonalHost, folderId?: string) {
  const [link, set] = useState<Pick<HostWorkspace, 'caller' | 'client' | 'error' | 'reconnecting'>>({});
  const [attempt, retry] = useState(0);
  const { status, registrationId } = host;
  useEffect(() => {
    if (status !== 'online') return;
    let active = true;
    const controller = new AbortController();
    const { signal } = controller;
    set(prev => prev.client ? { ...prev, reconnecting: true } : {});
    const start = async () => {
      if (!window.isSecureContext || !crypto.subtle || !window.indexedDB) throw new Error('unsupported');
      const caller = await knownCaller(owner) ?? await enroll(owner, signal);
      if (!active) return;
      set(prev => ({ ...prev, caller }));
      if (!folderId) return;
      const client = await connectHost(caller, registrationId, folderId, controller);
      if (!active || signal.aborted) throw new Error('disconnected');
      set({ caller, client });
      // Reopen a dropped transport once. Keep the transcript and draft mounted
      // during recovery. Failed handshakes and denied access never loop.
      signal.addEventListener('abort', () => {
        if (active) retry(n => n + 1);
      }, { once: true });
    };
    void start().catch(reason => {
      if (active) set(prev => ({ caller: prev.caller, error: failure(reason) }));
    });
    return () => { active = false; controller.abort(); };
  }, [owner, registrationId, folderId, status, attempt]);
  return { ...link, reconnect: () => retry(n => n + 1) };
}

function useHostProviders(client?: HostConnection, chat?: Chat) {
  const [providers, setProviders] = useState<Provider[]>([]);
  const [loadingProviders, loading] = useState(false);
  const [version, retry] = useState(0);
  const ready = !!chat;
  const runtime = chat?.providerId;
  useEffect(() => {
    if (!client || !ready) return;
    let live = true;
    loading(true);
    // Inspect only the runtime used by this conversation. A new chat needs the
    // full catalog. Older Hosts can return the full catalog in both cases.
    const query = { op: 'capabilities', runtime_id: runtime || undefined };
    void client.chat<{ capabilities: { providers: Provider[] } }>(query).then(result => {
      const rows = result.capabilities.providers;
      if (live && Array.isArray(rows)) setProviders(rows);
    }).catch(() => {
      if (live) setProviders([]);
    }).finally(() => { if (live) loading(false); });
    return () => { live = false; };
  }, [client, ready, runtime, version]);
  return { providers, loadingProviders, refreshProviders: () => retry(n => n + 1) };
}

function useHistory(key: string, client?: HostConnection) {
  const [directory, show] = useState<Directory>();
  const [selected, select] = useState<Chat>();
  const [listError, fail] = useState(false);
  const [revision, reload] = useState(0);
  const refresh = useCallback(() => reload(n => n + 1), []);
  useEffect(() => {
    if (!client) return;
    let live = true;
    fail(false);
    void readDirectory(client).then(data => {
      if (!live) return;
      show(data);
      let restored: string | null = null;
      try { restored = sessionStorage.getItem(key); } catch { /* Storage optional. */ }
      select(current => {
        if (current && !current.id) return current;
        return data.sessions.find(chat => chat.id === (current?.id ?? restored)) ?? data.sessions[0] ?? { id: '' };
      });
    }, () => { if (live) fail(true); });
    return () => { live = false; };
  }, [client, revision, key]);
  useEffect(() => {
    if (!selected?.id) return;
    try { sessionStorage.setItem(key, selected.id); } catch { /* Storage optional. */ }
  }, [key, selected?.id]);
  const catalog = useHostProviders(client, selected);
  return { directory, ...catalog, selected, select, refresh, listError };
}

function ActiveHost({ owner, host, children }: Props & { owner: string; host: PersonalHost }) {
  const [folderId, chooseFolder] = useState('');
  const [drawer, reveal] = useState<Drawer>(null);
  const folder = host.folders.find(item => item.id === folderId)
    ?? host.folders.find(item => item.home) ?? host.folders[0];
  useEffect(() => {
    try { localStorage.setItem('puppyone.ade.host.' + owner, host.deviceId); } catch { /* Storage optional. */ }
  }, [owner, host.deviceId]);
  return (
    <FolderScope key={[folder?.id, host.status].join('/')} owner={owner} host={host}
      folder={folder} chooseFolder={chooseFolder} drawer={drawer} reveal={reveal}>{children}</FolderScope>
  );
}

function FolderScope({ owner, host, folder, chooseFolder, drawer, reveal, children }: Props &
  Pick<HostWorkspace, 'host' | 'folder' | 'chooseFolder' | 'drawer' | 'reveal'> & { owner: string }) {
  const parent = usePersonal();
  const link = useConnection(owner, host, folder?.id);
  const history = useHistory(['puppyone.ade.chat', owner, host.deviceId, host.registrationId, folder?.id].join('/'), link.client);
  const active = { host, folder, chooseFolder, ...link, ...history, drawer, reveal };
  return <PersonalNavigation.Provider value={{ ...parent, active }}>{children}</PersonalNavigation.Provider>;
}

function HostDrawer({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { drawer, reveal, caller, host, folder, chooseFolder, client } = workspace;
  const [visited, setVisited] = useState(false);
  useEffect(() => { if (drawer === 'files') setVisited(true); }, [drawer]);
  return (
    <section className="po-host-drawer" hidden={!drawer}>
      <header className="ade-pane-header">
        <button className="ade-pane-action-btn" onClick={() => reveal('files')} aria-pressed={drawer === 'files'}
          aria-label={t('device.files')} title={t('device.files')}><Folder size={16} /></button>
        <button className="ade-pane-action-btn" onClick={() => reveal('screen')} aria-pressed={drawer === 'screen'}
          aria-label={t('device.screen')} title={t('device.screen')}><Laptop size={16} /></button>
        {drawer === 'files' && folder && (
          <select aria-label={t('device.folders')} value={folder.id} onChange={event => chooseFolder(event.target.value)}>
            {host.folders.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
          </select>
        )}
        <div className="ade-pane-header-spacer" />
        <button className="ade-pane-action-btn" aria-label={t('device.close')} onClick={() => reveal(null)}><X size={15} /></button>
      </header>
      {visited && <div className="personal-body" hidden={drawer !== 'files'}>
        {client && folder && <PersonalFiles client={client} />}
        {!folder && <div className="personal-center">{t('device.empty')}</div>}
      </div>}
      {drawer === 'screen' && caller && <PersonalScreen caller={caller} registration={host.registrationId} />}
    </section>
  );
}

export function PersonalBench({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { refreshMachines } = useAdeRuntime();
  const { host, error, folder, client, selected, drawer, reveal, listError } = workspace;
  const online = host.status === 'online';
  const message = !online ? host.status : undefined;
  let notice: AdeMessageKey | undefined = error;
  if (message) notice = `device.${message}`;
  else if (!folder) notice = 'device.empty';
  else if (listError) notice = 'device.readError';
  const retry = () => {
    if (!online) void refreshMachines();
    else if (listError && client) workspace.refresh();
    else workspace.reconnect();
  };
  const toggle = (
    <button className="ade-pane-action-btn" aria-pressed={!!drawer} title={t('device.drawer')}
      aria-label={t('device.drawer')} onClick={() => reveal(drawer ? null : 'files')}>
      <Laptop size={18} />
    </button>
  );
  return <div className="po-host-bench" data-drawer={drawer || undefined}>
    <div className="ade-pane" data-focused="true">
      {client && selected ? <PersonalChat workspace={workspace} client={client} selected={selected} trailing={toggle} /> : (
        <>
          <header className="ade-pane-header"><div className="ade-pane-header-spacer" />{online && toggle}</header>
          <div className="personal-center" role="status">
            {notice ? t(notice) : t('device.connecting')}
            {notice && <button className="ade-row-icon-btn" onClick={retry}>{t('device.again')}</button>}
          </div>
        </>
      )}
    </div>
    <HostDrawer workspace={workspace} />
  </div>;
}
