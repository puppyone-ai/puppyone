import { readFileSync } from 'node:fs';
import { beforeAll, expect, it, vi } from 'vitest';
import * as bindings from '@/packages/client-wasm/client_core';
import { chatCore, createChatCore, Frame } from '@/client/application/agent/presentation/chatCore';
import { projectChatHistoryToRuns } from '@/client/application/agent/chatHistory';
import { reduceLiveBatch } from '@/client/application/agent/liveBatch';
import { replyParts } from '@/client/application/agent/replyParts';
import { AgentProtocolError, type AgentRun, type AgentTool } from '@/client/application/agent/types';
import { makeRun, session } from './fixtures';

beforeAll(async () => {
  bindings.initSync({ module: new Uint8Array(readFileSync('packages/client-wasm/client_core_bg.wasm')) });
  await chatCore.warm();
  expect(chatCore.engine()).toBe('wasm');
});

it('agrees with the synchronous implementation across repeated cursors, gaps and state aliases', () => {
  const js = createChatCore();
  expect(js.engine()).toBe('typescript');
  expect(bindings.FrameAction).toMatchObject(Frame);
  const high = 2 ** 40;
  const ids = Float64Array.of(high + 1, 3, 3, high, 0, 2, Number.MAX_SAFE_INTEGER);
  expect([...chatCore.historyOrder(ids)]).toEqual([4, 5, 1, 3, 0, 6]);
  expect(chatCore.historyOrder(ids)).toEqual(js.historyOrder(ids));
  for (const state of [' ACTIVE ', 'needs-approval', 'outcome-unknown', 'idle', 'cancelled', 'error', '__proto__', '']) {
    expect(chatCore.historyState(state, 'queued')).toBe(js.historyState(state, 'queued'));
  }
  for (const cursor of [0, 1, high, Number.MAX_SAFE_INTEGER - 2]) {
    for (let i = 0; i < 64; i++) {
      const seq = Float64Array.from([cursor, cursor + 1, cursor + 1, cursor + 2, cursor + 2]);
      const kinds = Uint8Array.of(Frame.Text, i % 4, (i >> 2) % 4, i >> 4, Frame.Reset);
      expect(chatCore.streamPlan(cursor, seq, kinds)).toEqual(js.streamPlan(cursor, seq, kinds));
    }
  }
  expect(chatCore.engine()).toBe('wasm');
});

it('shares a pending init, can compute immediately and survives failed imports and traps', async () => {
  const load = vi.fn(async () => bindings);
  const core = createChatCore(load);
  const pending = [core.warm(), core.warm()];
  expect(core.engine()).toBe('typescript');
  expect(core.historyState('active', 'queued')).toBe('running');
  await Promise.all(pending);
  expect(load).toHaveBeenCalledOnce();
  expect(core.engine()).toBe('wasm');
  const denied = createChatCore(async () => { throw new Error('Policy'); });
  await denied.warm();
  expect(denied.engine()).toBe('typescript');
  const trap = vi.fn(() => { throw new WebAssembly.RuntimeError('Trap'); });
  const broken = createChatCore(async () => ({ ...bindings, history_state: trap }));
  await broken.warm();
  expect(broken.historyState('finished', 'queued')).toBe('succeeded');
  expect(broken.historyState('active', 'queued')).toBe('running');
  expect(trap).toHaveBeenCalledOnce();
  expect(broken.engine()).toBe('typescript');
});

it('projects real history in sequence order and discards overlapping page duplicates', () => {
  const record = (sequence: number, delta: string) => ({
    sequence, turn_id: 'first', kind: 'assistant.delta', emitted_at: session.created_at, envelope: { delta },
  });
  const history = {
    session: { id: session.id, created_at: session.created_at, updated_at: session.updated_at,
      title: 'Example', provider_id: 'codex', workspace_root: '/', last_sequence: 2 },
    last_sequence: 2, events: [record(2, '好'), record(1, '你'), record(1, '重复')],
  };
  expect(projectChatHistoryToRuns('project', '', history)[0].snapshot.text).toBe('你好');
  history.events.push(record(Number.MAX_SAFE_INTEGER + 1, '?'));
  expect(() => projectChatHistoryToRuns('project', '', history)).toThrow(AgentProtocolError);
  expect(chatCore.engine()).toBe('wasm');
});

it('locates tools by UTF-8 bytes in mixed CJK, emoji and hidden reasoning', () => {
  const text = '猫🐶ok';
  const raw = '前' + text;
  const cuts = Uint32Array.of(0, 1, 3, 5, 6, 8, 10, 12, 0xffffffff);
  expect([...chatCore.toolCuts(raw, cuts)]).toEqual([0, 0, 1, 1, 2, 2, 4, 6, 6]);
  expect(chatCore.toolCuts(raw, cuts)).toEqual(createChatCore().toolCuts(raw, cuts));
  const tool: AgentTool = { call_id: 'one', name: 'read', input: {}, state: 'completed', text_offset: 8 };
  expect(replyParts(raw, text, [tool])).toEqual([{ text: '猫' }, { tools: [tool] }, { text: '🐶ok' }]);
  expect(chatCore.engine()).toBe('wasm');
});

const delta = (id: number) => ({ id, event: 'text', data: { delta: String(id) } });
const reset = (data: AgentRun) => ({ id: data.sequence, event: 'reset', data });
const owned = (run: AgentRun) => run;
it('resumes a gap from the confirmed prefix exactly once and stops on terminal frames', async () => {
  const snapshot = vi.fn(async () => makeRun({ sequence: 2, snapshot: { text: '12' } }));
  const signal = new AbortController().signal;
  const run = await reduceLiveBatch({ snapshot, owned }, makeRun(), [delta(1), delta(3), delta(3), delta(4)], signal);
  expect(run.snapshot.text).toBe('1234');
  expect(snapshot).toHaveBeenCalledExactlyOnceWith('run-1', signal, 'session-1');
  const end = makeRun({ sequence: 8, state: 'succeeded', snapshot: { text: 'done' } });
  expect(await reduceLiveBatch({ snapshot, owned }, run, [reset(end), delta(9)], signal)).toEqual(end);
  expect(chatCore.engine()).toBe('wasm');
});

it('bounds stale snapshot retries, rejects foreign resets and ignores a late response', async () => {
  const control = new AbortController();
  const snapshot = vi.fn(async () => makeRun());
  await expect(reduceLiveBatch({ snapshot, owned }, makeRun(), [delta(3)], control.signal)).rejects.toThrow('caught up');
  expect(snapshot).toHaveBeenCalledOnce();
  const foreign = reset(makeRun({ sequence: 2, session_id: 'other' }));
  await expect(reduceLiveBatch({ snapshot, owned }, makeRun(), [foreign], control.signal)).rejects.toThrow(AgentProtocolError);
  snapshot.mockImplementationOnce(async () => { control.abort(); return makeRun({ sequence: 4 }); });
  const before = makeRun();
  expect(await reduceLiveBatch({ snapshot, owned }, before, [delta(1), delta(3)], control.signal)).toBe(before);
});

it('keeps the cursor through large batches and text resets', async () => {
  const signal = new AbortController().signal;
  const snapshot = vi.fn(async () => makeRun());
  const stream = Array.from({ length: 520 }, (_, i) => delta(i + 1));
  const result = await reduceLiveBatch({ snapshot, owned }, makeRun(), [
    ...stream, { event: 'text_reset', id: 521, data: { text: 'hello' } }, delta(522),
  ], signal);
  expect(result.snapshot.text).toBe('hello522');
  expect(result.sequence).toBe(522);
  expect(snapshot).not.toHaveBeenCalled();
});
