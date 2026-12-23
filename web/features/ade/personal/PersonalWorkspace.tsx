'use client';

import { ArrowLeft, Folder, MessageSquare, Monitor, RotateCw } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import type { PersonalHost } from '../store/personalHosts';
import { OpenPersonal } from './navigation';
import { type Caller, enroll, knownCaller } from './identity';
import { connectHost, type HostConnection } from './connection';
import { PersonalChat } from './PersonalChat';
import { PersonalFiles } from './PersonalFiles';
import { PersonalScreen } from './PersonalScreen';
import './personal.css';

type Tab = 'chat' | 'files' | 'screen';
const tabs = { chat: MessageSquare, files: Folder, screen: Monitor };

function Back({ onClick }: { onClick: () => void }) {
  const { t } = useAdeI18n();
  return <button type="button" onClick={onClick}><ArrowLeft size={16} />{t('device.back')}</button>;
}

// Select by signed-in owner and registration. A reinstalled or revoked host
// must never inherit a live connection or a draft from its predecessor.
export function PersonalRouter({ children }: { children: ReactNode }) {
  const { machineRows, userId, refreshMachines, personalHostsFailed } = useAdeRuntime();
  const { t } = useAdeI18n();
  const [selected, select] = useState<string | null>(null);
  const back = () => select(null);
  if (!selected) {
    return <OpenPersonal.Provider value={host => select([userId, host.deviceId, host.registrationId].join('/'))}>
      {children}
    </OpenPersonal.Provider>;
  }
  const row = machineRows.find(row => row.kind === 'personal'
    && [userId, row.host.deviceId, row.host.registrationId].join('/') === selected);
  return (
    <div className="ade-shell personal" data-workspace-view="ade">
      {userId && row?.kind === 'personal' ? (
        <Workspace key={selected} owner={userId} host={row.host} back={back} />
      ) : (
        <div className="personal-center">
          <Back onClick={back} />
          {personalHostsFailed
            ? <button onClick={() => void refreshMachines()}>{t('device.retry')}</button>
            : t('device.unavailable')}
        </div>
      )}
    </div>
  );
}

function Workspace({ owner, host, back }: { owner: string; host: PersonalHost; back: () => void }) {
  const { refreshMachines } = useAdeRuntime();
  const { t } = useAdeI18n();
  const [tab, setTab] = useState<Tab>('chat');
  const [folderId, choose] = useState('');
  const folder = host.folders.find(item => item.id === folderId)
    ?? host.folders.find(item => item.home) ?? host.folders[0];
  const [attempt, retry] = useState(0);
  const [access, setAccess] = useState<Caller | 'loading' | 'consent' | 'unsupported' | 'denied' | 'failed'>('loading');
  const [confirmed, confirm] = useState(false);

  useEffect(() => {
    if (host.status !== 'online') return;
    const controller = new AbortController();
    const { signal } = controller;
    setAccess('loading');
    const read = async () => {
      if (!window.isSecureContext || !crypto.subtle || !window.indexedDB) return setAccess('unsupported');
      const caller = confirmed ? await enroll(owner, signal) : await knownCaller(owner);
      if (!signal.aborted) setAccess(caller ?? 'consent');
    };
    void read().catch(error => {
      if (!signal.aborted) setAccess(error.name === 'NotSupportedError' ? 'unsupported' : 'failed');
    });
    return () => controller.abort();
  }, [owner, host.status, confirmed, attempt]);

  return (
    <>
      <header className="personal-head">
        <Back onClick={back} />
        <strong>{host.name}</strong>
        <span className="ade-device-status" data-status={host.status}>{t(`device.${host.status}`)}</span>
        <nav>
          {(Object.keys(tabs) as Tab[]).map(id => {
            const Icon = tabs[id];
            return <button key={id} aria-pressed={id === tab} onClick={() => setTab(id)}>
              <Icon size={16} />{t(`device.${id}`)}
            </button>;
          })}
        </nav>
        {folder && tab !== 'screen' && (
          <label className="personal-folder">
            <Folder size={15} />
            <select value={folder.id} onChange={event => choose(event.target.value)} aria-label={t('device.folders')}>
              {host.folders.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
            </select>
            <small>{t(folder.writable ? 'device.write' : 'device.read')}</small>
          </label>
        )}
      </header>
      {host.status !== 'online' && (
        <div className="personal-center">{t(`device.${host.status}`)}
          <button onClick={() => void refreshMachines()}>{t('device.again')}</button>
        </div>
      )}
      {host.status === 'online' && typeof access === 'string' && (
        <div className="personal-center" role="status">
          <Monitor size={32} />
          <strong>{host.name}</strong>
          <span>{t(`device.${access}`)}</span>
          {access === 'consent' && <button className="personal-action" onClick={() => confirm(true)}>{t('device.connect')}</button>}
          {access === 'failed' && <button onClick={() => retry(n => n + 1)}>{t('device.again')}</button>}
        </div>
      )}
      {host.status === 'online' && typeof access !== 'string' && (
        <>
          {folder ? (
            <Connected key={folder.id} caller={access} registration={host.registrationId} folder={folder.id} tab={tab} />
          ) : tab !== 'screen' && <div className="personal-center">{t('device.empty')}</div>}
          {tab === 'screen' && <PersonalScreen caller={access} registration={host.registrationId} />}
        </>
      )}
    </>
  );
}

function Connected({ caller, registration, folder, tab }: {
  caller: Caller; registration: string; folder: string; tab: Tab;
}) {
  const { t } = useAdeI18n();
  const [client, setClient] = useState<HostConnection>();
  const [error, setError] = useState<AdeMessageKey>();
  const [attempt, retry] = useState(0);
  const [visited, setVisited] = useState({ chat: tab === 'chat', files: tab === 'files' });
  useEffect(() => {
    if (tab !== 'screen') setVisited(old => old[tab] ? old : { ...old, [tab]: true });
  }, [tab]);
  const needed = visited.chat || visited.files;
  useEffect(() => {
    if (!needed) return;
    let active = true;
    const controller = new AbortController();
    setError(undefined);
    setClient(undefined);
    void connectHost(caller, registration, folder, controller).then(connection => {
      if (!active) return;
      setClient(connection);
      controller.signal.addEventListener('abort', () => {
        if (active) setError('device.failed');
      });
    }).catch(reason => {
      if (!active) return;
      if (reason.message === 'device_clock_skew') setError('device.clock');
      else if (/revoked|proof|not_allowed/.test(reason.message)) setError('device.denied');
      else setError('device.failed');
    });
    return () => { active = false; controller.abort(); };
  }, [caller, registration, folder, attempt, needed]);

  return (
    <div className="personal-body" hidden={tab === 'screen'}>
      {error && <div className="personal-center" role="alert">{t(error)}
        <button onClick={() => retry(n => n + 1)}><RotateCw size={14} />{t('device.again')}</button>
      </div>}
      {!error && !client && <div role="status" className="personal-center">{t('device.connecting')}</div>}
      {!error && client && (
        <>
          {visited.chat && <div hidden={tab !== 'chat'}><PersonalChat client={client} active={tab === 'chat'} /></div>}
          {visited.files && <div hidden={tab !== 'files'}><PersonalFiles client={client} /></div>}
        </>
      )}
    </div>
  );
}
