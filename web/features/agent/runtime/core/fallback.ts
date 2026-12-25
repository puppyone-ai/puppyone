import type { RunState } from '../types';
import type { ChatCore } from './chatCore';

// Keep the runtime import lazy. Parity tests check these codes against the
// generated bindings, including when the module is disabled by browser policy.
export const Frame = { Skip: 0, Text: 1, Reset: 2, Snapshot: 3 } as const;

function utf8Width(codePoint: number) {
  if (codePoint < 128) return 1;
  if (codePoint < 2048) return 2;
  return codePoint <= 65535 ? 3 : 4;
}

const states: Record<string, RunState> = {
  queued: 'queued', running: 'running', in_progress: 'running', active: 'running',
  waiting_approval: 'waiting_approval', needs_approval: 'waiting_approval', publishing: 'publishing',
  completed: 'succeeded', finished: 'succeeded', succeeded: 'succeeded', done: 'succeeded', idle: 'succeeded',
  stopped: 'stopped', cancelled: 'stopped', canceled: 'stopped', interrupted: 'stopped',
  failed: 'failed', error: 'failed', conflict: 'conflict', outcome_unknown: 'outcome_unknown',
};

/** Synchronous implementation for SSR, the first paint and restricted browsers. */
export const fallback: ChatCore = {
  history_state(raw) {
    return Object.hasOwn(states, raw) ? states[raw] : undefined;
  },
  history_order(ids) {
    const order = Uint32Array.from(ids.keys()).sort((a, b) => ids[a] - ids[b]);
    return order.filter((index, i) => !i || ids[index] !== ids[order[i - 1]]);
  },
  tool_cuts(text, offsets) {
    let bytes = 0, index = 0;
    return offsets.map(target => {
      while (index < text.length && bytes < target) {
        const cp = text.codePointAt(index)!;
        const width = utf8Width(cp);
        if (bytes + width > target) break;
        bytes += width;
        index += cp <= 65535 ? 1 : 2;
      }
      return index;
    });
  },
  stream_plan(cursor, ids, kinds) {
    const steps = new Uint8Array(ids.length);
    for (let i = 0; i < ids.length; ++i) {
      if (ids[i] <= cursor) continue;
      if (kinds[i] === Frame.Reset || (kinds[i] === Frame.Text && ids[i] === cursor + 1)) {
        steps[i] = kinds[i];
        cursor = ids[i];
      } else {
        steps[i] = Frame.Snapshot;
        return steps.subarray(0, i + 1);
      }
    }
    return steps;
  },
};
