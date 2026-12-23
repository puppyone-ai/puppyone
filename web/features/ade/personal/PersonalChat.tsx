import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { ChevronDown, RotateCw } from 'lucide-react';
import type { AgentRun, AgentTool } from '@/features/agent/runtime/types';
import { HostAgentMark } from '../agentMarks';
import { AdeComposer } from '../bench/AdeComposer';
import { AdeTranscript } from '../bench/AdeTranscript';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { createEmptyTranscript } from '../store/machinePoolHelpers';
import type { StagedImageAttachment } from '../types';
import type { HostConnection } from './connection';
import { type Chat, type Provider, type Run, running, submit } from './directory';
import type { HostWorkspace } from './navigation';

type Conversation = { client: HostConnection; selected: Chat; workspace: HostWorkspace };
const ignore = () => {};

function toTool(tool: NonNullable<Run['tools']>[number]): AgentTool {
  const state = ['waiting', 'approved', 'rejected', 'executing'].includes(tool.state)
    ? tool.state as AgentTool['state'] : 'completed';
  return {
    call_id: tool.callId, name: tool.name, input: tool.input ?? {}, text_offset: tool.textOffset,
    state, result: { content: [{ type: 'text', text: tool.outputText ?? '' }], isError: tool.isError || tool.state === 'failed' },
  };
}

// The ADE renderer takes an immutable transcript. A Host run never enters the
// cloud machine pool or gets routed through the project API.
export function hostRun(run: Run): AgentRun {
  return {
    project_id: '', id: run.id, session_id: run.sessionId, request_id: run.requestId,
    agent_id: run.providerId ?? '', provider_id: run.providerId, prompt: run.prompt,
    state: run.state as AgentRun['state'], sequence: run.sequence ?? 0, stop_requested: !!run.stopRequested,
    snapshot: { text: run.assistantText, error_message: run.errorMessage || run.errorCode },
    created_at: run.createdAt ?? '', updated_at: run.updatedAt ?? '', publication: null,
    tools: run.tools?.map(toTool),
  };
}

function useRuns(client: HostConnection, id: string) {
  const [runs, show] = useState<Run[]>([]);
  const [pending, setPending] = useState(!!id);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const refresh = () => retry(n => n + 1);
  useEffect(() => {
    if (!id) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const load = async () => {
      try {
        const result = await client.chat<{ runs: Run[] }>({ op: 'get_runs', session_id: id }, id);
        if (!live) return;
        if (!Array.isArray(result.runs) || result.runs.some(run => run.sessionId !== id)) throw new Error();
        show(result.runs);
        fail(false);
        if (running(result.runs.at(-1))) timer = setTimeout(load, 1250);
      } catch {
        if (live) fail(true);
      } finally {
        if (live) setPending(false);
      }
    };
    void load();
    return () => { live = false; clearTimeout(timer); };
  }, [id, client, attempt]);
  return { runs, show, failed, pending, refresh };
}

function modelList(provider?: Provider) {
  if (provider?.modelInfos?.length) return provider.modelInfos;
  return provider?.models?.map(id => ({ id, displayName: id, isDefault: false })) ?? [];
}

function ProviderPicker({ provider, providers, model, change, fixed }: {
  provider?: Provider; providers: Provider[]; model: string; fixed: boolean;
  change: (provider: string, model: string) => void;
}) {
  const { t } = useAdeI18n();
  const models = modelList(provider);
  const defaultModel = models.find(item => item.isDefault);
  return <div className="po-host-picker">
    {provider && !fixed && <label>
      <select aria-label={t('device.agent')} value={provider.id} onChange={event => change(event.target.value, '')}>
        {providers.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
      </select><ChevronDown size={13} />
    </label>}
    {provider && <label>
      <HostAgentMark id={provider.iconKey || provider.id} color />
      {models.length > 0 ? <>
        <select aria-label={t('device.model')} value={model || defaultModel?.id || ''} onChange={event => change(provider.id, event.target.value)}>
          {!defaultModel && <option value="">{t('device.default')}</option>}
          {models.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
        </select><ChevronDown size={13} />
      </> : <span>{provider.displayName || provider.id}</span>}
    </label>}
  </div>;
}

function HostComposer({ selected, client, workspace, busy, disabled, onRun, stop, stopping }: Conversation & {
  busy: boolean; disabled: boolean; onRun: (run: Run) => void; stop: () => void; stopping: boolean;
}) {
  const { t } = useAdeI18n();
  const { dark } = useAdeRuntime();
  const [sending, send] = useState(false);
  const [uncertain, warn] = useState(false);
  const [draft, edit] = useState('');
  const [attachments, attach] = useState<StagedImageAttachment[]>([]);
  const [agent, choose] = useState('');
  const [model, setModel] = useState('');
  const { providers } = workspace;
  const providerId = selected.providerId || agent || providers[0]?.id;
  const provider = providers.find(item => item.id === providerId);
  const post = async () => {
    if (sending || disabled || uncertain || busy) return;
    send(true);
    try {
      const run = await submit(client, {
        requestId: crypto.randomUUID(), sessionId: selected.id || undefined, providerId, modelId: model || undefined,
        parts: [
          ...attachments.map(({ name, mimeType, dataBase64 }) => ({
            type: 'attachment' as const, kind: 'image' as const, name, mimeType, dataBase64,
          })),
          { type: 'text', text: draft.trim() },
        ],
      });
      edit('');
      attach([]);
      onRun(run);
      if (!selected.id) workspace.select({ id: run.sessionId, title: draft.trim(), providerId });
      workspace.refresh();
    } catch {
      warn(true);
    } finally {
      send(false);
    }
  };
  return <div className="po-host-compose">
    {uncertain && <div className="ade-composer-notice" role="alert">{t('device.sentUnknown')}
      <button onClick={() => { warn(false); workspace.refresh(); }}>{t('device.again')}</button>
    </div>}
    <AdeComposer draft={draft} dark={dark} attachments={attachments} isEmptyTeamDraft={false} visibility="private"
      isRunning={busy} isStopping={stopping} isBusy={sending} sendBlocked={disabled || uncertain}
      placeholder={selected.id ? t('device.reply') : t('askPlaceholder')}
      onDraftChange={edit} onVisibilityChange={ignore} onAddAttachments={items => attach(old => [...old, ...items])}
      onRemoveAttachment={id => attach(old => old.filter(item => item.id !== id))}
      onSubmit={() => void post()} onStop={stop}
      hostPicker={<ProviderPicker provider={provider} providers={providers} model={model} fixed={!!selected.providerId}
        change={(id, name) => { choose(id); setModel(name); }} />} />
  </div>;
}

function ConversationPane({ selected, client, workspace }: Conversation) {
  const { t } = useAdeI18n();
  const { userId } = useAdeRuntime();
  const { runs, show, pending, failed, refresh } = useRuns(client, selected.id);
  const [resolving, resolve] = useState<string | null>(null);
  const [error, fail] = useState(false);
  const transcript = useMemo(() => ({
    ...createEmptyTranscript(), sessionId: selected.id || null, loading: pending, runs: runs.map(hostRun),
    error: failed || error ? t('device.readError') : null, resolving,
  }), [selected.id, pending, runs, failed, error, t, resolving]);
  const control = async (runId: string, action: object, key: string) => {
    if (resolving) return;
    resolve(key);
    try {
      await client.chat({ op: 'control', run_id: runId, action }, selected.id);
      refresh();
    } catch { fail(true); } finally { resolve(null); }
  };
  const tail = runs.at(-1);
  const composer = <HostComposer selected={selected} client={client} workspace={workspace}
    busy={running(tail)} disabled={!!workspace.reconnecting || failed || pending || tail?.state === 'waiting_approval'}
    onRun={run => { show(prev => [...prev, run]); refresh(); }}
    stop={() => { if (tail) void control(tail.id, { action: 'stop' }, 'stop'); }} stopping={resolving === 'stop'} />;
  return <div className="ade-conversation-stage">
    <AdeTranscript projectId="" transcript={transcript} currentUserId={userId} isTeamSpace={false}
      ownerUserId={userId} ownerName={null} visibility="private" canRun
      onLoadEarlier={ignore} onDismissError={() => { fail(false); refresh(); }}
      onApprove={(id, call, allow) => void control(id, {
        action: 'resolve_approval', call_id: call, decision_id: crypto.randomUUID(), allow,
      }, call)}
      onOpenFile={() => workspace.reveal('files')} onOpenHtmlArtifact={ignore}
      footerComposer={composer} />
  </div>;
}

export function PersonalChat({ selected, client, workspace, trailing }: Conversation & { trailing: ReactNode }) {
  const { t } = useAdeI18n();
  const provider = workspace.providers.find(item => item.id === selected.providerId);
  return <>
    <header className="ade-pane-header" data-multi-pane="false">
      <div className="ade-pane-identity">
        {selected.id && <HostAgentMark id={provider?.iconKey || selected.providerId} />}
        <span className="ade-pane-title">{selected.title || t('device.new')}</span>
        {selected.id && <button className="ade-pane-action-btn po-host-refresh" aria-label={t('device.refresh')}
          onClick={workspace.refresh}><RotateCw size={13} /></button>}
      </div>
      <div className="ade-pane-header-spacer" />
      {trailing}
    </header>
    <ConversationPane key={selected.id} selected={selected} client={client} workspace={workspace} />
  </>;
}
