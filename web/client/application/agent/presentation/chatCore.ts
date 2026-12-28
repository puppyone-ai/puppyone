import type { RunState } from '../types';
import { fallback } from './fallback';

import type { ChatCore } from './contract';
export type { ChatCore } from './contract';
export { Frame } from './fallback';

import { loadClient } from '@/client/bindings/runtime';

async function loadPresentation(): Promise<ChatCore> {
  const { history_order, history_state, stream_plan, tool_cuts } = await loadClient();
  return { history_order, history_state, stream_plan, tool_cuts };
}

/** No user state in this module. A load races the first API request without
 * holding up its response. One failed import/trap disables Wasm for this page.
 * Only pure functions may be retried, never a fetch, submit or approval. */
export function createChatCore(load: () => Promise<ChatCore> = loadPresentation) {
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
