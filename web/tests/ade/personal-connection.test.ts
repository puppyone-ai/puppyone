import { describe, expect, it, vi } from 'vitest';
import { keepAlive, RpcChannel, type HostConnection } from '@/features/ade/personal/connection';
import { readDirectory, submit } from '@/features/ade/personal/directory';
import type { Session } from '@/packages/host-wasm/host_core';

function loopback() {
  const bytes = new TextEncoder();
  const requests: object[] = [];
  const write = async (data: Uint8Array) => { requests.push(JSON.parse(new TextDecoder().decode(data))); };
  const controller = new AbortController();
  let deliver: (data: Uint8Array) => void = () => {};
  const open = async (_files: boolean, receive: typeof deliver) => {
    deliver = receive;
    return { write, free: vi.fn() };
  };
  const client = new RpcChannel({ open } as unknown as Session, false, controller.signal);
  return { client, requests, controller, send: (line: string) => {
    for (const byte of bytes.encode(line)) deliver(Uint8Array.of(byte));
  } };
}

describe('personal Host Channel 1', () => {
  it('allows slow provider discovery without extending ordinary requests', async () => {
    vi.useFakeTimers();
    const { client, controller, send } = loopback();
    try {
      const catalog = client.request({ op: 'capabilities', runtime_id: 'antigravity' });
      const history = expect(client.request({ op: 'list_sessions' })).rejects.toThrow('timeout');
      await vi.advanceTimersByTimeAsync(31000);
      await history;
      send('{"id":1,"result":{"capabilities":{"providers":[]}}}\n');
      await expect(catalog).resolves.toEqual({ capabilities: { providers: [] } });
    } finally { controller.abort(); vi.useRealTimers(); }
  });

  it('keeps idle sessions alive beyond the Host timeout and stops on exit', async () => {
    vi.useFakeTimers();
    const controller = new AbortController();
    try {
      const ping = vi.fn().mockResolvedValue(undefined);
      keepAlive({ ping }, controller);
      await vi.advanceTimersByTimeAsync(41000);
      expect(ping).toHaveBeenCalledTimes(4);
      expect(controller.signal.aborted).toBe(false);
      controller.abort();
      await vi.advanceTimersByTimeAsync(20000);
      expect(ping).toHaveBeenCalledTimes(4);
    } finally { controller.abort(); vi.useRealTimers(); }
  });

  it('closes a stalled transport without queueing more pings', async () => {
    vi.useFakeTimers();
    const controller = new AbortController();
    try {
      const ping = vi.fn().mockReturnValue(new Promise(() => {}));
      keepAlive({ ping }, controller);
      await vi.advanceTimersByTimeAsync(31000);
      expect(controller.signal.aborted).toBe(true);
      expect(ping).toHaveBeenCalledTimes(1);
    } finally { controller.abort(); vi.useRealTimers(); }
  });

  it('multiplexes fragmented UTF-8, out-of-order responses and pushes', async () => {
    const { client, requests, controller, send } = loopback();
    const one = client.request({ op: 'get_runs', session_id: 's' }, 's');
    const two = client.request({ op: 'capabilities' });
    await Promise.resolve();
    expect(requests[0]).toEqual({ id: 1, workspace_session: 's', request: { op: 'get_runs', session_id: 's' } });
    send('{"id":0,"push":{}}\n{"id":2,"result":"好"}\n{"id":1,"result":[]}\n');
    expect(await Promise.all([one, two])).toEqual([[], '好']);
    const pending = client.request({ op: 'list_sessions' });
    controller.abort();
    await expect(pending).rejects.toThrow('disconnected');
    await expect(client.request({})).rejects.toThrow('unavailable');
  });

  it('keeps the directory revision and excludes archived rows across pages', async () => {
    const chat = vi.fn()
      .mockResolvedValueOnce({ next: 1, directory: {
        projects: [{ id: 'p', name: 'Project' }], revision: 'rev', sessions: [{ id: 'old', archived: true }],
      } })
      .mockResolvedValueOnce({ next: 0, directory: {
        projects: [], revision: 'rev', sessions: [{ id: 's', projectId: 'p' }],
      } });
    const result = await readDirectory({ chat } as unknown as HostConnection);
    expect(chat.mock.calls[1][0]).toMatchObject({ offset: 1, revision: 'rev' });
    expect(result.sessions).toEqual([{ id: 's', projectId: 'p' }]);
  });

  it('rejects changed directories and never falls back on permission errors', async () => {
    const chat = vi.fn()
      .mockResolvedValueOnce({ next: 1, directory: { projects: [], revision: 'one', sessions: [{ id: 's' }] } })
      .mockResolvedValueOnce({ next: 0, directory: { projects: [], revision: 'two', sessions: [{ id: 't' }] } })
      .mockRejectedValueOnce(new Error('permission_denied'));
    const client = { chat } as unknown as HostConnection;
    await expect(readDirectory(client)).rejects.toThrow('invalid_page');
    await expect(readDirectory(client)).rejects.toThrow('permission_denied');
    expect(chat).toHaveBeenCalledTimes(3);
  });

  it('queries a receipt once instead of resending and rejects another session’s receipt', async () => {
    const chat = vi.fn().mockRejectedValueOnce(new Error('timeout'))
      .mockResolvedValueOnce({ run: { sessionId: 'wrong', requestId: 'key' } });
    const turn = { sessionId: 's', requestId: 'key', parts: [] };
    await expect(submit({ chat } as unknown as HostConnection, turn)).rejects.toThrow('outcome_unknown');
    expect(chat.mock.calls).toEqual([
      [{ op: 'submit', turn }, 's'], [{ op: 'receipt', request_id: 'key' }, 's'],
    ]);
  });
});
