import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { RotateCw } from 'lucide-react';
import type { AgentRun, AgentTool } from '@/client/application/agent/types';
import { toolState } from '@/client/application/agent/toolState';
import { ChatPane, ChatLauncher, Conversation as ChatConversation } from '../bench/ChatPane';
import { AdeComposer } from '../bench/AdeComposer';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { createEmptyTranscript } from '../store/machinePoolHelpers';
import type { StagedImageAttachment } from '../types';
import { usePersonalRuns } from './usePersonalRuns';
import { PersonalSkeleton } from './PersonalSkeleton';
import type { PersonalSession } from '@/client/application/personal/session';
import { type Chat, type Run, running, submit } from '@/client/application/personal/directory';
import { usePersonalPicker } from './PersonalPicker';
import type { PersonalWorkspaceState } from './navigation';

type Conversation = { client?: PersonalSession; selected: Chat; workspace: PersonalWorkspaceState };
const ignore = () => {};

function toTool(tool: NonNullable<Run['tools']>[number]): AgentTool {
  const state = toolState(tool.state);
  return {
    call_id: tool.callId, name: tool.name, input: tool.input ?? {}, text_offset: tool.textOffset,
    origin: tool.origin, state,
    result: {
      content: [{ type: 'text', text: tool.outputText ?? '' }, ...(tool.media ?? []).map(media => ({
        type: 'image', mimeType: media.mimeType, data: media.dataBase64, text: media.alt,
      }))],
      isError: tool.isError || state === 'failed',
    },
  };
}

// The ADE renderer takes an immutable transcript. A Server run never enters the
// cloud machine pool or gets routed through the project API.
const projected = new WeakMap<Run, AgentRun>();
const toolLists = new WeakMap<NonNullable<Run['tools']>, AgentTool[]>();
export function personalRun(run: Run): AgentRun {
  const previous = projected.get(run);
  if (previous) return previous;
  const tools = run.tools && (toolLists.get(run.tools) ?? run.tools.map(toTool));
  if (run.tools && tools) toolLists.set(run.tools, tools);
  const value: AgentRun = {
    project_id: '', id: run.id, session_id: run.sessionId, request_id: run.requestId,
    agent_id: run.providerId ?? '', provider_id: run.providerId, prompt: run.prompt,
    state: run.state as AgentRun['state'], sequence: run.sequence ?? 0, stop_requested: !!run.stopRequested,
    snapshot: { text: run.assistantText, reply_phase: run.replyPhase, code: run.errorCode,
      error_message: run.errorMessage || run.errorCode },
    created_at: run.createdAt ?? '', updated_at: run.updatedAt ?? '', publication: null,
    tools,
  };
  projected.set(run, value);
  return value;
}

const PersonalComposer = memo(function PersonalComposer({ selected, client, workspace, busy, disabled, onRun, stop, stopping }: Conversation & {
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
  const { picker, providerId, options, resetMode, ready } = usePersonalPicker(workspace, selected.providerId);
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
  return <div ref={form}>
    {uncertain && <div className="ade-composer-notice" role="alert">{t('device.sentUnknown')}
      <button onClick={() => { warn(false); workspace.refresh(); }}>{t('device.again')}</button>
    </div>}
    <AdeComposer draft={draft} dark={dark} attachments={attachments} isEmptyTeamDraft={false} visibility="private"
      isRunning={busy} isStopping={stopping} isBusy={sending} sendBlocked={!client || !ready || disabled || uncertain}
      placeholder={selected.id ? t('device.reply') : t('askPlaceholder')}
      onDraftChange={edit} onVisibilityChange={ignore} onAddAttachments={items => attach(old => [...old, ...items])}
      onRemoveAttachment={id => attach(old => old.filter(item => item.id !== id))}
      onSubmit={() => void post()} onStop={stop}
      controls={picker} />
  </div>;
});

const PAGE_SIZE = 24;

function ConversationPane({ selected, client, workspace }: Conversation) {
  const { t } = useAdeI18n();
  const { userId } = useAdeRuntime();
  const { runs, submitted, pending, failed, refresh } = usePersonalRuns(client, selected.id);
  const [limit, extend] = useState(PAGE_SIZE);
  const visibleRuns = useMemo(() => runs.slice(-limit).map(personalRun), [runs, limit]);
  const [resolving, resolve] = useState<string | null>(null);
  const [error, fail] = useState(false);
  const transcript = useMemo(() => ({
    ...createEmptyTranscript(), sessionId: selected.id || null, loading: pending, runs: visibleRuns, hasEarlier: runs.length > limit,
    error: failed || error ? t('device.readError') : null, resolving,
  }), [selected.id, pending, visibleRuns, runs.length, limit, failed, error, t, resolving]);
  const control = useCallback(async (runId: string, key: string, allow?: boolean) => {
    if (!client || resolving) return;
    resolve(key);
    try {
      if (allow === undefined) await client.stop(selected.id, runId);
      else await client.decide(selected.id, runId, key, allow);
      refresh();
    } catch { fail(true); } finally { resolve(null); }
  }, [client, resolving, selected.id, refresh]);
  const tail = runs.at(-1);
  const runId = tail?.id;
  const stop = useCallback(() => { if (runId) void control(runId, 'stop'); }, [runId, control]);
  const { reveal } = workspace;
  const openFiles = useCallback(() => reveal('files'), [reveal]);
  const composer = <PersonalComposer selected={selected} client={client} workspace={workspace}
    busy={running(tail)} disabled={!!workspace.reconnecting || failed || pending || tail?.state === 'waiting_approval'}
    onRun={submitted} stop={stop} stopping={resolving === 'stop'} />;
  if (!selected.id) return <ChatLauncher>{composer}</ChatLauncher>;
  return <ChatConversation projectId="" transcript={transcript} currentUserId={userId} isTeamSpace={false}
      ownerUserId={userId} ownerName={null} visibility="private" canRun
      onLoadEarlier={() => extend(value => value + PAGE_SIZE)} onDismissError={() => { fail(false); refresh(); }}
      onApprove={(id, call, allow) => void control(id, call, allow)}
      onOpenFile={openFiles} onOpenHtmlArtifact={ignore}
      loadingPlaceholder={<PersonalSkeleton kind="chat" />} footerComposer={composer} />;
}

export function PersonalChat({ selected, client, workspace, trailing }: Conversation & { trailing: ReactNode }) {
  const { t } = useAdeI18n();
  const provider = workspace.providers.find(item => item.id === selected.providerId);
  return <ChatPane blank={!selected.id} header={{
    title: selected.id ? selected.title || t('device.new') : undefined,
    provider: provider?.iconKey || selected.providerId || 'unknown',
    secondary: <button className="ade-pane-action-btn po-server-refresh" aria-label={t('device.refresh')}
      onClick={workspace.refresh}><RotateCw size={13} /></button>,
    trailing,
  }}>
    <ConversationPane key={selected.id} selected={selected} client={client} workspace={workspace} />
  </ChatPane>;
}
