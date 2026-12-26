import { projectAgents } from '@/client/application/agent/projectAgents';
import { reduceLiveBatch } from '@/features/agent/runtime/liveBatch';
import { raw as sendRaw } from '@/client/cloud_access/api';
import type { WebAgentClient } from '@/features/agent/runtime/client';
import { AgentProtocolError, runActive, type AgentRun, type AgentSession } from '@/features/agent/runtime/types';
import { chatAppsApi, type SlackOrigin } from '../chatApps/api';
import type { ComputeState, MachinePresence, WorkbenchMemberPresence } from '../types';
import {
  delay,
  formatError,
  getErrorCode,
  type WorkbenchStatusPayload,
} from './machinePoolHelpers';
import { startFailure, waitForCompute } from '../byo/byoTurn';
import { providerMatches } from './agentAdmission';
import { canFollowPersistedHistory } from './machinePoolRun';

export interface PresencePayload {
  members?: WorkbenchMemberPresence[];
  activity_buckets?: number[];
  active_runs?: number;
}

export function projectPresence(payload: PresencePayload): MachinePresence {
  const members = Array.isArray(payload?.members) ? payload.members : [];
  return {
    members,
    starMembers: members.map(m => ({ id: m.user_id, here: m.here, working: m.working })),
    activityBuckets: Array.isArray(payload?.activity_buckets) ? payload.activity_buckets : [],
    activeRuns: typeof payload?.active_runs === 'number' ? payload.active_runs : 0,
  };
}

export function workspaceFromPayload(project: string,
  payload: WorkbenchStatusPayload | WorkbenchStatusPayload['workspace'] | null | undefined) {
  if (!payload) return null;
  const ws = 'workspace' in payload ? payload.workspace : payload;
  if (!ws || !('id' in ws) || !('state' in ws)) return null;
  if (ws.project_id && ws.project_id !== project) throw new AgentProtocolError('Cloud computer identity changed.');
  return ws;
}

// Coalesce status and Screen access checks within one pool. A read never wakes a computer.
export function createWorkbenchReader(
  record: (projectId: string, payload: WorkbenchStatusPayload) => WorkbenchStatusPayload['workspace'],
) {
  const pending = new Map<string, Promise<WorkbenchStatusPayload | null>>();
  return (projectId: string): Promise<WorkbenchStatusPayload | null> => {
    const existing = pending.get(projectId);
    if (existing) return existing;
    const task = sendRaw<WorkbenchStatusPayload>(['computers.status', projectId])
      .then(payload => {
        const workspace = record(projectId, payload);
        return { workspace, sandbox: workspace?.sandbox ?? payload?.sandbox };
      })
      .catch(() => null)
      .finally(() => pending.delete(projectId));
    pending.set(projectId, task);
    return task;
  };
}

export async function runWorkbenchWakeFlow(params: {
  projectId: string;
  prevCompute: ComputeState;
  signal: AbortSignal;
  recordPayload: (payload: WorkbenchStatusPayload) => WorkbenchStatusPayload['workspace'];
  setCompute: (state: ComputeState) => void;
}): Promise<string | null> {
  const { projectId, prevCompute, recordPayload, setCompute, signal } = params;
  const read = async (step: 'open' | 'poll' | 'status') => {
    const payload = await sendRaw<WorkbenchStatusPayload>(
      [step === 'open' ? 'computers.open' : 'computers.status', projectId],
      { signal }, step === 'poll' ? 'wait_seconds=10' : '',
    );
    signal.throwIfAborted();
    return recordPayload(payload);
  };
  const gen = prevCompute.status === 'connecting' ? prevCompute.generation + 1 : 1;
  setCompute({ status: 'connecting', generation: gen, detail: 'Checking machine…' });

  try {
    const ws = await waitForCompute(projectId, signal, step => {
      return read(step === 'open' || step === 'poll' ? step : 'status');
    }, 500);
    return ws.id;
  } catch (error) {
    const { code, message, retryable } = startFailure(error);
    if (!signal.aborted) setCompute({ status: 'failed', message, code, retryable });
    return null;
  }
}

/** After a disconnect the VM can sleep before the terminal frame arrives. Only
 * a matching, closed history turn can finish this observer. Never adopt its cursor. */
async function persistedEnd(client: WebAgentClient, current: AgentRun | undefined, signal: AbortSignal) {
  if (!current) return null;
  const { runs } = await client.history(current.session_id, signal);
  const end = runs.find(r => r.request_id === current.id || r.id === current.id);
  if (!end || runActive(end) || signal.aborted) return null;
  if (current.provider_id && end.provider_id && !providerMatches(current.provider_id, end.provider_id)) {
    throw new AgentProtocolError('Cloud Agent returned a different provider.');
  }
  return { ...current, state: end.state, updated_at: end.updated_at, stop_requested: end.stop_requested,
    snapshot: { ...current.snapshot, ...end.snapshot, text: end.snapshot.text || current.snapshot.text },
    tools: end.tools?.length ? end.tools : current.tools };
}

function hostAsleep(error: unknown) {
  return ['cloud_computer_no_host', 'device_unavailable', 'host_run_not_found'].includes(getErrorCode(error) ?? '');
}

interface Observation {
  client: WebAgentClient;
  remoteSessionId: string;
  runId: string;
  initialSequence: number;
  signal: AbortSignal;
  getRun: () => AgentRun | undefined;
  acceptRun: (run: AgentRun) => void;
  setReconnecting: (reconnecting: boolean) => void;
  setError: (error: string) => void;
  onFinished: () => void;
}

function observationCursor({ getRun, acceptRun, signal, setReconnecting, onFinished }: Observation, run: AgentRun) {
  if (signal.aborted) return null;
  acceptRun(run);
  if (signal.aborted) return null;
  setReconnecting(false);
  const current = getRun();
  if (current && runActive(current)) return current.sequence;
  onFinished();
  return null;
}

export async function runSseObservationLoop(params: Observation): Promise<void> {
  const {
    client,
    remoteSessionId,
    runId,
    initialSequence,
    signal,
    getRun,
    acceptRun,
    setReconnecting,
    setError,
    onFinished,
  } = params;
  let cursor = initialSequence;
  let failures = 0;
  let checkHistory = false;

  while (!signal.aborted) {
    try {
      if (checkHistory) {
        checkHistory = false;
        const end = await persistedEnd(client, getRun(), signal);
        if (signal.aborted) return;
        if (end) { acceptRun(end); onFinished(); return; }
      }
      for await (const batch of client.events(runId, cursor, signal, remoteSessionId)) {
        if (signal.aborted) break;
        const initial = getRun();
        if (!initial || initial.id !== runId || initial.session_id !== remoteSessionId) return;
        const result = await reduceLiveBatch(client, initial, batch, signal);
        const next = observationCursor(params, result);
        if (next === null) return;
        cursor = next;
        failures = 0;
      }
      if (signal.aborted) break;
      const snap = await client.snapshot(runId, signal, remoteSessionId);
      const next = observationCursor(params, snap);
      if (next === null) return;
      cursor = next;
      await delay(250, signal);
    } catch (error) {
      if (signal.aborted) break;
      checkHistory = hostAsleep(error);
      if (!canFollowPersistedHistory(error)) {
        setError(formatError(error));
        setReconnecting(false);
        break;
      }
      setReconnecting(true);
      await delay(Math.min(30_000, 1000 * 2 ** Math.min(failures++, 5)), signal);
    }
  }
}

export async function fetchProjectSessionBundle(client: WebAgentClient, signal: AbortSignal): Promise<{
  defaultAgentId: string | null;
  sessions: AgentSession[];
  origins: Map<string, SlackOrigin> | null;
}> {
  const [agentIds, hostSessions, origins] = await Promise.all([
    projectAgents(client.projectId, signal).catch(() => [] as string[]),
    client.projectSessions(signal),
    chatAppsApi.origins(client.projectId).catch(() => null),
  ]);
  const deduped = new Map<string, AgentSession>();
  for (const item of hostSessions) deduped.set(item.id, item);
  const sessions = [...deduped.values()].sort((a, b) => b.updated_at.localeCompare(a.updated_at));
  return { defaultAgentId: agentIds[0] ?? null, sessions, origins };
}
