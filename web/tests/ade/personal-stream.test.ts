import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RpcChannel, type ServerChannel } from '@/client/server_access/personal/connection';
import { PersonalSession } from '@/client/application/personal/session';
import type { Run, RunEvent } from '@/client/application/personal/directory';
import { historyFor } from '@/client/application/personal/resources';
import { applyEvents, followRun } from '@/client/application/personal/runStream';
import { usePersonalRuns, warmChat } from '@/features/ade/personal/usePersonalRuns';
import type { Session } from '@/packages/ssh-wasm/ssh_core';

const run: Run = {
  id: 'r', sessionId: 's', requestId: 'key', state: 'running', sequence: 2, prompt: 'Hello', assistantText: '你',
};
const event = (seq: number, kind: RunEvent['kind']): RunEvent => ({ runId: 'r', seq, kind });
const delta = (seq: number, text: string) => event(seq, { type: 'text_delta', delta: text });
const terminal = { ...run, sequence: 4, state: 'succeeded', assistantText: '你好！', replyPhase: 'completed' as const };

function transport() {
  let receive!: (bytes: Uint8Array) => void;
  const sent: object[] = [];
  const open = async (_files: boolean, accept: typeof receive) => {
    receive = accept;
    return { free() {}, write(bytes: Uint8Array) { sent.push(JSON.parse(new TextDecoder().decode(bytes))); } };
  };
  const controller = new AbortController();
  const channel = new RpcChannel({ open } as unknown as Session, false, controller.signal);
  const push = (events: RunEvent[]) => ({ id: 0, push: { type: 'run_events', subscription_id: 'sub', events } });
  return {
    channel, controller, sent, push, ack: { id: 1, result: { kind: 'subscribed', subscription_id: 'sub' } },
    send(...lines: object[]) {
      receive(new TextEncoder().encode(lines.map(line => JSON.stringify(line) + '\n').join('')));
    },
  };
}

function host() {
  const listeners: Parameters<RpcChannel['subscribe']>[1][] = [];
  const detach = vi.fn();
  const subscribe = vi.fn((_run: Run, listener: typeof listeners[number]) => { listeners.push(listener); return detach; });
  const chat = vi.fn();
  const port: ServerChannel = { chat, subscribe, files: vi.fn() };
  const client = new PersonalSession(port);
  const publish = vi.fn(), fail = vi.fn();
  return { client, listeners, subscribe, detach, chat, publish, fail, start: () => followRun(client, run, publish, fail) };
}

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('Channel 1 event delivery', () => {
  it('shares one speculative read with the click and only subscribes on selection', async () => {
    const h = host();
    let done!: (value: object) => void;
    h.chat.mockReturnValue(new Promise(resolve => { done = resolve; }));
    warmChat(h.client, 's');
    warmChat(h.client, 'other');
    expect(h.chat).toHaveBeenCalledTimes(1);
    expect(h.subscribe).not.toHaveBeenCalled();
    const view = renderHook(() => usePersonalRuns(h.client, 's'));
    await act(async () => { done({ runs: [run] }); });
    expect(view.result.current.runs.at(-1)).toEqual(run);
    expect(h.chat).toHaveBeenCalledTimes(1);
    expect(h.subscribe).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it('follows the submit receipt immediately without re-reading the entire chat', async () => {
    const h = host();
    h.chat.mockResolvedValue({ runs: [] });
    const view = renderHook(() => usePersonalRuns(h.client, 's'));
    await waitFor(() => expect(view.result.current.pending).toBe(false));
    act(() => view.result.current.submitted(run));
    expect(h.chat).toHaveBeenCalledTimes(1);
    expect(h.subscribe).toHaveBeenCalledTimes(1);
    expect(view.result.current.runs).toEqual([run]);
    act(() => h.listeners[0].closed('capability_revoked'));
    expect(view.result.current.failed).toBe(true);
    expect(h.detach).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it('binds the subscriber before the very next line of the same SSH read', async () => {
    const t = transport();
    const events = vi.fn(), closed = vi.fn();
    const stop = t.channel.subscribe(run, { events, closed });
    await Promise.resolve();
    expect(t.sent).toEqual([{ id: 1, workspace_session: 's',
      request: { op: 'subscribe_events', run_id: 'r', after_seq: 2 } }]);
    t.send(t.ack, { id: 0, push: { type: 'agent_catalog_changed' } }, t.push([delta(3, '好')]));
    expect(events).toHaveBeenCalledWith([delta(3, '好')]);
    stop();
    stop();
    await Promise.resolve();
    t.send(t.push([delta(4, 'wrong')]));
    expect(events).toHaveBeenCalledTimes(1);
    expect(t.sent.slice(1)).toEqual([{ id: 2, workspace_session: 's',
      request: { op: 'unsubscribe_events', subscription_id: 'sub' } }]);
    t.controller.abort();
    expect(closed).not.toHaveBeenCalled();
  });

  it('unsubscribes even when a chat closes before its acknowledgement', async () => {
    const t = transport();
    const events = vi.fn(), closed = vi.fn();
    t.channel.subscribe(run, { events, closed })();
    await Promise.resolve();
    t.send(t.ack, t.push([delta(3, 'late')]));
    await Promise.resolve();
    expect(t.sent).toHaveLength(2);
    expect(events).not.toHaveBeenCalled();
    t.controller.abort();
  });

  it('keeps tool offsets and replaces tools by id without mutating history', () => {
    const tool = { callId: 'one', state: 'executing', name: 'read', textOffset: 6 };
    const result = applyEvents(run, [
      delta(2, 'duplicate'), { ...delta(3, 'other'), runId: 'foreign' }, delta(3, '好'), delta(3, 'duplicate'),
      event(4, { type: 'tool_started', tool }),
      event(5, { type: 'tool_completed', tool: { ...tool, state: 'completed' } }),
      event(6, { type: 'state_changed', state: 'waiting_approval' }),
    ]);
    expect(result).toMatchObject({ sequence: 6, assistantText: '你好', state: 'waiting_approval',
      tools: [{ ...tool, state: 'completed' }] });
    expect(run.assistantText).toBe('你');
    expect(run.tools).toBeUndefined();
    expect(applyEvents(run, [delta(4, 'gap')])).toBeUndefined();
  });

  it('accepts authoritative resets and same-cursor terminal records but excludes cross-chat data', () => {
    expect(applyEvents(run, [event(9, { type: 'reset', run: { ...run, assistantText: 'replace' } })]))
      .toMatchObject({ sequence: 9, assistantText: 'replace' });
    expect(applyEvents(run, [event(2, { type: 'terminal', run: { ...terminal, sequence: 2 } })]))
      .toMatchObject({ state: 'succeeded', assistantText: terminal.assistantText });
    for (const mismatch of [{ sessionId: 'b' }, { id: 'b' }, { requestId: 'b' }]) {
      expect(applyEvents(run, [event(4, { type: 'terminal', run: { ...terminal, ...mismatch } })])).toBeUndefined();
    }
    expect(applyEvents(terminal, [delta(5, 'stale')])).toBe(terminal);
  });

  it('recovers from a missing delta by receipt and resumes at the verified cursor', async () => {
    vi.useFakeTimers();
    const h = host();
    h.chat.mockResolvedValue({ run: { ...run, sequence: 3, assistantText: '你好' } });
    const stop = h.start();
    h.listeners[0].events([delta(4, 'gap')]);
    expect(h.publish).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(251);
    expect(h.chat).toHaveBeenCalledWith({ op: 'receipt', request_id: 'key' }, 's');
    expect(h.subscribe.mock.calls[1][0].sequence).toBe(3);
    h.listeners[1].events([event(4, { type: 'terminal', run: terminal })]);
    expect(h.publish).toHaveBeenLastCalledWith(terminal);
    await vi.advanceTimersByTimeAsync(30000);
    expect(h.chat).toHaveBeenCalledTimes(1);
    stop();
  });

  it('does not let an idle lookup roll back newer text or delay terminal delivery', async () => {
    vi.useFakeTimers();
    const h = host();
    let done!: (value: object) => void;
    h.chat.mockReturnValue(new Promise(resolve => { done = resolve; }));
    const stop = h.start();
    await vi.advanceTimersByTimeAsync(20001);
    h.listeners[0].events([delta(3, '好'), event(4, { type: 'terminal', run: terminal })]);
    expect(h.publish).toHaveBeenCalledWith(terminal);
    done({ run });
    await vi.advanceTimersByTimeAsync(25000);
    expect(h.publish).toHaveBeenCalledTimes(1);
    expect(h.detach).toHaveBeenCalledTimes(1);
    stop();
  });

  it('uses incremental polling on an older host and never retries a send', async () => {
    vi.useFakeTimers();
    const h = host();
    h.chat.mockResolvedValueOnce({ events: [delta(3, '好')] })
      .mockResolvedValueOnce({ events: [event(4, { type: 'terminal', run: terminal })] });
    const stop = h.start();
    h.listeners[0].closed('unsupported');
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.chat.mock.calls.map(([q]) => q)).toEqual([2, 3].map(after_seq => ({ op: 'poll_events', run_id: 'r', after_seq })));
    expect(h.publish).toHaveBeenLastCalledWith(terminal);
    stop();
  });

  it('coalesces a burst, keeps history identities, and resumes from the last cursor after switching', async () => {
    const h = host();
    const prev = { ...terminal, id: 'old' };
    h.chat.mockResolvedValue({ runs: [prev, run] });
    const paint = vi.fn();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { paint.mockImplementation(cb); return 1; });
    vi.stubGlobal('cancelAnimationFrame', vi.fn());
    const view = renderHook(() => usePersonalRuns(h.client, 's'));
    await waitFor(() => expect(h.subscribe).toHaveBeenCalledTimes(1));
    act(() => { h.listeners[0].events([delta(3, '好')]); h.listeners[0].events([delta(4, '🌊')]); });
    expect(view.result.current.runs[1]).toBe(run);
    act(() => { paint(); });
    expect(view.result.current.runs[0]).toBe(prev);
    expect(view.result.current.runs[1].assistantText).toBe('你好🌊');
    act(() => h.listeners[0].events([delta(5, '！')]));
    view.unmount();
    expect(historyFor(h.client).chats.peek('s')?.at(-1)?.assistantText).toBe('你好🌊！');
    const next = renderHook(() => usePersonalRuns(h.client, 's'));
    expect(h.subscribe.mock.calls[1][0].sequence).toBe(5);
    expect(h.chat).toHaveBeenCalledTimes(1);
    next.unmount();
  });
});
