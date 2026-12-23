import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { RotateCw } from 'lucide-react';
import type { AgentRun, AgentTool } from '@/features/agent/runtime/types';
import { HostAgentMark } from '../agentMarks';
import { AdeComposer } from '../bench/AdeComposer';
import { AdeTranscript } from '../bench/AdeTranscript';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { createEmptyTranscript } from '../store/machinePoolHelpers';
import type { StagedImageAttachment } from '../types';
import { historyFor } from './hostResources';
import { HostSkeleton } from './HostSkeleton';
import type { HostConnection } from './connection';
import { type Chat, type Run, running, submit } from './directory';
import { useHostPicker } from './HostPicker';
import type { HostWorkspace } from './navigation';

type Conversation = { client?: HostConnection; selected: Chat; workspace: HostWorkspace };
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

function useRuns(client: HostConnection | undefined, id: string) {
  const cached = id && client ? historyFor(client).chats.peek(id) : undefined;
  const [runs, show] = useState<Run[]>(cached ?? []);
  const [pending, setPending] = useState(!!id && !cached);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const refresh = () => retry(n => n + 1);
  useEffect(() => {
    if (!client || !id) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const load = async () => {
      try {
        const snapshot = await historyFor(client).chats.read(id, async () => {
          const result = await client.chat<{ runs: Run[] }>({ op: 'get_runs', session_id: id }, id);
          if (!Array.isArray(result.runs) || result.runs.some(run => run.sessionId !== id)) throw new Error();
          return result.runs;
        }, attempt > 0);
        if (!live) return;
        show(snapshot);
        fail(false);
        if (running(snapshot.at(-1))) timer = setTimeout(load, 1250);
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

function HostComposer({ selected, client, workspace, busy, disabled, onRun, stop, stopping }: Conversation & {
  busy: boolean; disabled: boolean; onRun: (run: Run) => void; stop: () => void; stopping: boolean;
}) {
  const { t } = useAdeI18n();
  const { dark } = useAdeRuntime();
  const [sending, send] = useState(false);
  const [uncertain, warn] = useState(false);
  const { drafts } = workspace;
  const [draft, setDraft] = useState(() => drafts.get(selected.id) ?? '');
  const edit = (text: string) => {
    setDraft(text);
    if (text) drafts.set(selected.id, text);
    else drafts.delete(selected.id);
  };
  const [attachments, attach] = useState<StagedImageAttachment[]>([]);
  const { picker, providerId, options, resetMode, ready } = useHostPicker(workspace, selected.providerId);
  const post = async () => {
    if (!client || !ready || sending || disabled || uncertain || busy) return;
    send(true);
    try {
      const run = await submit(client, {
        requestId: crypto.randomUUID(), sessionId: selected.id || undefined, providerId, ...options,
        parts: [
          ...attachments.map(({ name, mimeType, dataBase64 }) => ({
            type: 'attachment' as const, kind: 'image' as const, name, mimeType, dataBase64,
          })),
          { type: 'text', text: draft.trim() },
        ],
      });
      if (drafts.get(selected.id) === draft) edit('');
      attach([]);
      resetMode();
      onRun(run);
      if (!selected.id && form.current) workspace.select({ id: run.sessionId, title: draft.trim(), providerId });
      workspace.refresh();
    } catch {
      warn(true);
    } finally {
      send(false);
    }
  };
  const form = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!selected.id) form.current?.querySelector('textarea')?.focus({ preventScroll: true });
  }, [selected]);
  return <div ref={form} className="po-host-compose">
    {uncertain && <div className="ade-composer-notice" role="alert">{t('device.sentUnknown')}
      <button onClick={() => { warn(false); workspace.refresh(); }}>{t('device.again')}</button>
    </div>}
    <AdeComposer draft={draft} dark={dark} attachments={attachments} isEmptyTeamDraft={false} visibility="private"
      isRunning={busy} isStopping={stopping} isBusy={sending} sendBlocked={!client || !ready || disabled || uncertain}
      placeholder={selected.id ? t('device.reply') : t('askPlaceholder')}
      onDraftChange={edit} onVisibilityChange={ignore} onAddAttachments={items => attach(old => [...old, ...items])}
      onRemoveAttachment={id => attach(old => old.filter(item => item.id !== id))}
      onSubmit={() => void post()} onStop={stop}
      hostPicker={picker} />
  </div>;
}

const PAGE_SIZE = 24;

function ConversationPane({ selected, client, workspace }: Conversation) {
  const { t } = useAdeI18n();
  const { userId } = useAdeRuntime();
  const { runs, show, pending, failed, refresh } = useRuns(client, selected.id);
  const [limit, extend] = useState(PAGE_SIZE);
  const visibleRuns = useMemo(() => runs.slice(-limit).map(hostRun), [runs, limit]);
  const [resolving, resolve] = useState<string | null>(null);
  const [error, fail] = useState(false);
  const transcript = useMemo(() => ({
    ...createEmptyTranscript(), sessionId: selected.id || null, loading: pending, runs: visibleRuns, hasEarlier: runs.length > limit,
    error: failed || error ? t('device.readError') : null, resolving,
  }), [selected.id, pending, visibleRuns, runs.length, limit, failed, error, t, resolving]);
  const control = async (runId: string, action: object, key: string) => {
    if (!client || resolving) return;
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
      onLoadEarlier={() => extend(value => value + PAGE_SIZE)} onDismissError={() => { fail(false); refresh(); }}
      onApprove={(id, call, allow) => void control(id, {
        action: 'resolve_approval', call_id: call, decision_id: crypto.randomUUID(), allow,
      }, call)}
      onOpenFile={() => workspace.reveal('files')} onOpenHtmlArtifact={ignore}
      loadingPlaceholder={<HostSkeleton kind="chat" />} footerComposer={composer} />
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
