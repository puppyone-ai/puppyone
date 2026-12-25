import { chatCore, Frame } from '@/features/agent/runtime/core/chatCore';
import type { HostConnection } from './connection';
import { type Run, type RunEvent, running } from './directory';

export function liveRun(run?: Run): run is Run {
  return !!run && (running(run) || run.state === 'waiting_approval');
}

export async function readRuns(client: HostConnection, id: string) {
  const { runs } = await client.chat<{ runs: Run[] }>({ op: 'get_runs', session_id: id }, id);
  if (!Array.isArray(runs) || runs.some(run => run.sessionId !== id)) throw new Error('invalid_history');
  return runs;
}

function matches(a: Run, b?: Run | null): b is Run {
  return !!b && b.id === a.id && b.sessionId === a.sessionId && (!a.requestId || b.requestId === a.requestId);
}

function increment(run: Run, { kind, seq }: RunEvent): Run | undefined {
  switch (kind.type) {
    case 'text_delta':
      if (typeof kind.delta !== 'string') return;
      return { ...run, assistantText: run.assistantText + kind.delta, replyPhase: 'streaming', sequence: seq };
    case 'tool_started':
    case 'tool_updated':
    case 'tool_completed': {
      const tools = run.tools?.slice() ?? [];
      if (!kind.tool?.callId) return;
      const index = tools.findIndex(t => t.callId === kind.tool.callId);
      tools[index < 0 ? tools.length : index] = kind.tool;
      return { ...run, sequence: seq, tools };
    }
    case 'state_changed':
      return { ...run, sequence: seq, state: kind.state, errorCode: kind.error_code, errorMessage: kind.error_message };
    default: return; // Newer event kinds need an authoritative record.
  }
}

function restore(run: Run, next: Run, seq: number, terminal: boolean) {
  if (!matches(run, next) || (terminal && liveRun(next))) return;
  if (seq < (run.sequence ?? 0) || !liveRun(run)) return run;
  if (seq === (run.sequence ?? 0) && liveRun(next)) {
    if (run.stopRequested && !next.stopRequested) return run;
    if (next.tools?.some(t => t.state === 'waiting' && run.tools?.some(old =>
      old.callId === t.callId && ['approved', 'rejected', 'completed', 'failed'].includes(old.state)))) return run;
  }
  return { ...next, sequence: Math.max(seq, next.sequence ?? 0) };
}

// The shared planner's Text opcode means a contiguous increment. Channel 1
// uses the same cursor for text, tool and lifecycle events. Never apply a
// suffix over a missing event, even if a later push looks well-formed.
export function applyEvents(initial: Run, events: RunEvent[]): Run | undefined {
  const batch = events.filter(event => event?.runId === initial.id);
  if (!batch.length) return initial;
  if (batch.some(e => !Number.isSafeInteger(e.seq) || e.seq < 0 || !e.kind || typeof e.kind !== 'object')) return;
  const steps = chatCore.streamPlan(initial.sequence ?? 0, Float64Array.from(batch, e => e.seq),
    Uint8Array.from(batch, e => 'run' in e.kind ? Frame.Reset : Frame.Text));
  let run = initial;
  for (const [i, step] of steps.entries()) {
    const { kind, seq } = batch[i];
    if (step === Frame.Snapshot) return;
    const snapshot = kind.type === 'reset' || kind.type === 'terminal';
    if (!snapshot && (step === Frame.Skip || seq <= (run.sequence ?? 0) || !liveRun(run))) continue;
    const next = snapshot ? restore(run, kind.run, seq, kind.type === 'terminal') : increment(run, batch[i]);
    if (!next) return;
    run = next;
  }
  return run;
}

async function receipt(client: HostConnection, run: Run) {
  if (run.requestId) {
    const reply = await client.chat<{ run?: Run }>({ op: 'receipt', request_id: run.requestId }, run.sessionId)
      .catch((error: Error) => {
        if (error.message !== 'unsupported') throw error;
        return undefined;
      });
    if (matches(run, reply?.run)) return reply.run;
  }
  const snapshot = (await readRuns(client, run.sessionId)).find(other => matches(run, other));
  if (!snapshot) throw new Error('missing_run');
  return snapshot;
}

const SILENT_MS = 20000;
const DENIED = ['permission_denied', 'unauthorized', 'invalid_input', 'capability_revoked'];

// One owner per visible active run. No retries for submit/control. All
// recovery reads are anchored to the original run, session and request.
export function followRun(client: HostConnection, initial: Run, publish: (run: Run) => void, fail: () => void) {
  void chatCore.warm();
  let current = initial;
  let stopped = false;
  let retry = 250;
  let timer: ReturnType<typeof setTimeout>;
  let unsubscribe: (() => void) | undefined;
  let legacy = !client.subscribe;
  let receiptOnly = false;
  let idleSince = Date.now();
  let checking: Promise<Run> | undefined;

  function detach() {
    clearTimeout(timer);
    unsubscribe?.();
    unsubscribe = undefined;
  }
  function stop() { stopped = true; detach(); }
  function accept(run: Run) {
    if (stopped || current === run) return;
    current = run;
    idleSince = Date.now();
    retry = 250;
    publish(run);
    if (!liveRun(run)) stop();
  }
  async function reconcile() {
    const snapshot = await (checking ??= receipt(client, current).finally(() => { checking = undefined; }));
    const seq = snapshot.sequence ?? 0;
    if (seq > (current.sequence ?? 0) || (seq === (current.sequence ?? 0) && !liveRun(snapshot))) accept(snapshot);
  }
  function watchdog() {
    clearTimeout(timer);
    // Don't block pushes on an idle receipt lookup.
    timer = setTimeout(() => {
      void reconcile().catch(() => {}).finally(() => { if (unsubscribe && !stopped) watchdog(); });
    }, SILENT_MS);
  }
  function recover(reason: string) {
    if (stopped) return;
    detach();
    if (DENIED.includes(reason)) { stop(); fail(); return; }
    if (reason === 'unsupported') {
      legacy = true;
      void poll();
      return;
    }
    timer = setTimeout(async () => {
      try { await reconcile(); } catch { if (!stopped) { stop(); fail(); } }
      if (!stopped) start();
    }, retry);
    retry = Math.min(retry * 2, 4000);
  }
  async function poll() {
    try {
      if (receiptOnly) await reconcile();
      else {
        const request = { op: 'poll_events', run_id: current.id, after_seq: current.sequence ?? 0 };
        const { events } = await client.chat<{ events: RunEvent[] }>(request, current.sessionId);
        if (stopped) return;
        const next = Array.isArray(events) && applyEvents(current, events);
        if (next) accept(next);
        if (!next || Date.now() - idleSince >= SILENT_MS) {
          await reconcile();
          idleSince = Date.now();
        }
      }
    } catch (error) {
      if (stopped) return;
      if (!receiptOnly && error instanceof Error && error.message === 'unsupported') receiptOnly = true;
      else { stop(); fail(); return; }
    }
    if (!stopped) timer = setTimeout(poll, receiptOnly ? 1000 : 250);
  }
  function start() {
    if (legacy || !client.subscribe) { void poll(); return; }
    unsubscribe = client.subscribe(current, {
      events(batch) {
        if (stopped) return;
        const next = applyEvents(current, batch);
        if (!next) return recover('gap');
        if (next === current) return;
        accept(next);
        if (!stopped) watchdog();
      },
      closed: recover,
    });
    watchdog();
  }
  if (liveRun(initial)) start();
  return stop;
}
