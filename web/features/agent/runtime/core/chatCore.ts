import type { RunState } from '../types';
import { fallback } from './fallback';

export type ChatCore = Pick<typeof import('@/packages/chat-wasm/chat_core'),
  'history_order' | 'history_state' | 'stream_plan' | 'tool_cuts'>;

export { Frame } from './fallback';

async function loadWasm(): Promise<ChatCore> {
  const bindings = await import('@/packages/chat-wasm/chat_core');
  await bindings.default();
  return bindings;
}

/** No user state in this module. A load races the first API request without
 * holding up its response. One failed import/trap disables Wasm for this page.
 * Only pure functions may be retried, never a fetch, submit or approval. */
export function createChatCore(load = loadWasm) {
  let active: ChatCore = fallback;
  let pending: Promise<void> | undefined;
  function warm() {
    if (typeof window === 'undefined' || typeof WebAssembly === 'undefined') return;
    pending ??= load().then(core => { active = core; }).catch(() => { active = fallback; });
    return pending;
  }
  function compute<T>(call: (core: ChatCore) => T): T {
    if (active === fallback) return call(active);
    try {
      return call(active);
    } catch {
      active = fallback;
      return call(fallback);
    }
  }
  return {
    warm,
    engine: () => active === fallback ? 'typescript' : 'wasm',
    historyOrder: (ids: Float64Array) => compute(core => core.history_order(ids)),
    historyState: (raw: string, defaultState: RunState): RunState => {
      const key = raw.trim().toLowerCase().replaceAll('-', '_');
      return (compute(core => core.history_state(key)) as RunState | undefined) ?? defaultState;
    },
    toolCuts: (text: string, offsets: Uint32Array) => compute(core => core.tool_cuts(text, offsets)),
    streamPlan: (cursor: number, ids: Float64Array, kinds: Uint8Array) =>
      compute(core => core.stream_plan(cursor, ids, kinds)),
  };
}

export const chatCore = createChatCore();
