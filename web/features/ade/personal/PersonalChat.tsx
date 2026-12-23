import { useEffect, useRef, useState } from 'react';
import { ArrowUp, RotateCw, SquarePen } from 'lucide-react';
import { PersonalMarkdown } from './PersonalMarkdown';
import { AgentTileGlyph } from '../agentMarks';
import { providerOf } from '../sidebar/sidebarHelpers';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import type { HostConnection } from './connection';
import { type Chat, type Directory, type Provider, type Run, readDirectory, running, submit } from './directory';

function Turns({ runs }: { runs: Run[] }) {
  const { t } = useAdeI18n();
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  useEffect(() => {
    const el = scroller.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [runs]);
  return <div className="personal-scroll" ref={scroller} onScroll={event => {
    const el = event.currentTarget;
    pinned.current = el.scrollTop + el.clientHeight >= el.scrollHeight - 60;
  }}>
    <article>{runs.map(run => <section key={run.id}>
      {run.prompt && <p className="personal-prompt">{run.prompt}</p>}
      {run.tools?.map((tool, index) => <details key={index}>
        <summary>{tool.name} · {tool.state}</summary><pre>{tool.outputText}</pre>
      </details>)}
      <PersonalMarkdown text={run.assistantText} />
      {running(run) && <small>{t('device.running')}</small>}
      {run.state === 'waiting_approval' && <small>{t('device.approval')}</small>}
      {run.state === 'stopped' && <small>{t('device.stopped')}</small>}
      {(run.errorMessage || run.errorCode) && <p role="alert">{run.errorMessage || run.errorCode}</p>}
    </section>)}</article>
  </div>;
}

function useRuns(client: HostConnection, selected: Chat, active: boolean, sending: boolean) {
  const [runs, show] = useState<Run[] | null>(selected.id ? null : []);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);

  useEffect(() => {
    if (!active || !selected.id || sending) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const load = async () => {
      try {
        const result = await client.chat<{ runs: Run[] }>({ op: 'get_runs', session_id: selected.id }, selected.id);
        if (!live) return;
        if (!Array.isArray(result.runs) || result.runs.some(run => run.sessionId !== selected.id)) throw new Error();
        show(result.runs);
        fail(false);
        if (running(result.runs.at(-1))) timer = setTimeout(load, 1250);
      } catch {
        if (live) fail(true);
      }
    };
    void load();
    return () => { live = false; clearTimeout(timer); };
  }, [selected.id, client, attempt, active, sending]);

  return { runs, show, failed, retry };
}

function Conversation({ client, selected, active, providers, onSent }: {
  client: HostConnection; selected: Chat; active: boolean; providers: Provider[]; onSent: (chat: Chat) => void;
}) {
  const { t } = useAdeI18n();
  const [sending, send] = useState(false);
  const { runs, show, failed, retry } = useRuns(client, selected, active, sending);
  const busy = running(runs?.at(-1));
  return <main>
    <div className="personal-title">
      <strong>{selected.title || t('device.new')}</strong>
      {selected.id && <button aria-label={t('device.again')} onClick={() => retry(n => n + 1)}><RotateCw size={14} /></button>}
    </div>
    {failed && <div className="personal-center" role="alert">{t('device.readError')}</div>}
    {!failed && !runs && <div className="personal-center">{t('device.loading')}</div>}
    {!failed && runs && <Turns runs={runs} />}
    <Composer client={client} selected={selected} providers={providers} disabled={sending || busy || !runs || failed}
      sending={sending} send={send} retry={retry} onSent={(run, chat) => {
        show(current => [...(current ?? []), run]);
        onSent(chat);
      }} />
  </main>;
}

function providerModels(provider?: Provider) {
  if (provider?.modelInfos?.length) return provider.modelInfos;
  return provider?.models?.map(id => ({ id, displayName: id }));
}

function Composer({ client, selected, providers, sending, send, disabled, onSent, retry }: {
  client: HostConnection; selected: Chat; providers: Provider[]; sending: boolean; disabled: boolean;
  send: (state: boolean) => void; onSent: (run: Run, chat: Chat) => void; retry: (fn: (n: number) => number) => void;
}) {
  const { t } = useAdeI18n();
  const [uncertain, warn] = useState(false);
  const [draft, edit] = useState('');
  const [agent, choose] = useState('');
  const [model, setModel] = useState('');
  const providerId = selected.providerId || agent || providers[0]?.id;
  const provider = providers.find(item => item.id === providerId);
  const models = providerModels(provider);
  const locked = disabled || uncertain;

  const post = async () => {
    if (locked || !draft.trim()) return;
    send(true);
    try {
      const run = await submit(client, {
        requestId: crypto.randomUUID(), sessionId: selected.id || undefined,
        providerId, modelId: model || undefined, parts: [{ type: 'text', text: draft.trim() }],
      });
      edit('');
      onSent(run, { id: run.sessionId, title: selected.title || draft.trim(), providerId });
    } catch {
      warn(true);
    } finally {
      send(false);
    }
  };
  return (
    <div className="personal-compose">
      {uncertain && <p role="alert">{t('device.sentUnknown')}
        <button onClick={() => { warn(false); retry(n => n + 1); }}>{t('device.again')}</button>
      </p>}
      <textarea value={draft} disabled={sending} placeholder={t('device.message')} aria-label={t('device.message')}
        onChange={event => edit(event.target.value)} onKeyDown={event => {
          if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            void post();
          }
        }} />
      <div>
        {selected.providerId ? <small>{provider?.displayName || selected.providerId}</small> : providers.length > 0 &&
          <select aria-label={t('device.agent')} value={providerId} onChange={event => { choose(event.target.value); setModel(''); }}>
            {providers.map(item => <option key={item.id} value={item.id}>{item.displayName}</option>)}
          </select>}
        {!!models?.length && <select aria-label={t('device.model')} value={model} onChange={event => setModel(event.target.value)}>
          <option value="">{t('device.default')}</option>
          {models.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
        </select>}
        <button className="personal-action" disabled={locked || !draft.trim()} aria-label={t('device.send')}
          onClick={() => void post()}><ArrowUp size={17} /></button>
      </div>
    </div>
  );
}

export function PersonalChat({ client, active }: { client: HostConnection; active: boolean }) {
  const { t } = useAdeI18n();
  const { dark } = useAdeRuntime();
  const [directory, setDirectory] = useState<Directory>();
  const [providers, setProviders] = useState<Provider[]>([]);
  const [failed, fail] = useState(false);
  const [selected, select] = useState<Chat>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    fail(false);
    void readDirectory(client).then(data => { if (live) setDirectory(data); }, () => { if (live) fail(true); });
    return () => { live = false; };
  }, [client, attempt]);
  useEffect(() => {
    let live = true;
    void client.chat<{ capabilities: { providers: Provider[] } }>({ op: 'capabilities' }).then(result => {
      if (live && Array.isArray(result.capabilities.providers)) setProviders(result.capabilities.providers);
    }).catch(() => {});
    return () => { live = false; };
  }, [client]);
  const groups = directory?.projects.length ? directory.projects : [{ id: '', name: '' }];
  const newChat = { id: '' };
  return <>
    <aside>
      <div className="personal-title">
        <button onClick={() => select(newChat)}><SquarePen size={15} />{t('device.new')}</button>
        <button aria-label={t('device.again')} onClick={() => retry(n => n + 1)}><RotateCw size={14} /></button>
      </div>
      {failed && <p role="alert">{t('device.readError')}</p>}
      {!failed && !directory && <p>{t('device.loading')}</p>}
      {!failed && directory?.sessions.length === 0 && <p>{t('device.none')}</p>}
      {directory && groups.map(group => {
        const rows = directory.sessions.filter(row => !group.id || row.projectId === group.id);
        return rows.length > 0 && <div key={group.id}>
          {group.name && <h3>{group.name}</h3>}
          {rows.map(row => <button key={row.id} aria-pressed={row.id === selected?.id} onClick={() => select(row)}>
            <AgentTileGlyph dark={dark} brand={providerOf(row.providerId ?? null)} size={16} />
            <span>{row.title || t('device.new')}</span>
          </button>)}
        </div>;
      })}
    </aside>
    {selected ? <Conversation key={selected.id} client={client} selected={selected} providers={providers} active={active}
      onSent={chat => { if (!selected.id) select(chat); retry(n => n + 1); }} />
      : <main className="personal-center">{t('device.pick')}</main>}
  </>;
}
