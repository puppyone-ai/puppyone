import { chatCore, Frame } from './presentation/chatCore';
import type { WebAgentClient } from './client';
import { AgentProtocolError, runActive, type AgentEvent, type AgentRun } from './types';

function frameKind(event: AgentEvent) {
  if (event.event === 'reset') return Frame.Reset;
  if (event.event === 'text' || event.event === 'text_reset') return Frame.Text;
  return Frame.Snapshot;
}

function applyText(run: AgentRun, event: AgentEvent): AgentRun {
  const payload = event.data as { delta?: string; text?: string };
  const reset = event.event === 'text_reset';
  const value = reset ? payload?.text : payload?.delta;
  if (typeof value !== 'string') throw new AgentProtocolError('Cloud Agent returned invalid text.');
  const text = reset ? value : ((run.snapshot.text ?? '') + value).slice(-200_000);
  return { ...run, sequence: event.id, snapshot: { ...run.snapshot, text, reply_phase: 'streaming' } };
}

/** Apply one validated network batch atomically. The planner sees only cursor
 * metadata. Run identity, authenticated snapshots and cancellation stay here. */
export async function reduceLiveBatch(
  client: Pick<WebAgentClient, 'snapshot' | 'owned'>,
  initial: AgentRun,
  batch: AgentEvent[],
  signal: AbortSignal,
): Promise<AgentRun> {
  let run = initial;
  const ids = Float64Array.from(batch, event => event.id);
  const kinds = Uint8Array.from(batch, frameKind);
  let next = 0;
  let lastGap = -1;
  while (!signal.aborted && runActive(run) && next < batch.length) {
    // Each gap stops the plan. Bound copies for coalesced streams with
    // many snapshot-only events, even when the transport sends a large chunk.
    const end = next + 256;
    const plan = chatCore.streamPlan(run.sequence, ids.subarray(next, end), kinds.subarray(next, end));
    for (const action of plan) {
      if (!runActive(run)) break;
      const event = batch[next];
      if (action === Frame.Snapshot) {
        // A read can cover exactly the missing prefix. Re-plan this same
        // event once from the confirmed cursor, even across a batch boundary.
        if (next === lastGap) throw new Error('Cloud Agent snapshot has not caught up yet.');
        lastGap = next;
        const snapshot = await client.snapshot(run.id, signal, run.session_id);
        if (signal.aborted) return initial;
        if (snapshot.sequence < run.sequence) throw new Error('Cloud Agent snapshot is behind the live stream.');
        run = snapshot;
        break;
      }
      next++;
      if (action === Frame.Skip) continue;
      if (action === Frame.Reset) {
        const reset = client.owned(event.data as AgentRun);
        if (reset.id !== initial.id || reset.session_id !== initial.session_id || reset.sequence !== event.id) {
          throw new AgentProtocolError('Cloud Agent reset identity changed.');
        }
        run = reset;
      } else {
        run = applyText(run, event);
      }
    }
  }
  return run;
}
