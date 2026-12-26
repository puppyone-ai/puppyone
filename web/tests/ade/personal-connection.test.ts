import { describe, expect, it, vi } from 'vitest';
import { channels, keepAlive, RpcChannel, type ServerChannel } from '@/client/server_access/personal/connection';
import { PersonalSession } from '@/client/application/personal/session';
import { readDirectory, submit } from '@/client/application/personal/directory';
import { SessionReads, IdleLinks } from '@/client/application/personal/resources';
import type { Caller } from '@/client/cloud_access/computerIdentity';
import type { Session } from '@/packages/ssh-wasm/ssh_core';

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
  it('coalesces concurrent history reads and never lets a stale result replace a refresh', async () => {
    const cache = new SessionReads<string>(2);
    let finish!: (value: string) => void;
    const first = cache.read('a', () => new Promise(resolve => { finish = resolve; }));
    expect(cache.read('a', async () => 'duplicate')).toBe(first);
    await cache.read('a', async () => 'newer', true);
    finish('stale');
    await first;
    expect(cache.peek('a')).toBe('newer');
    await cache.read('b', async () => 'another');
    await cache.read('c', async () => 'next');
    expect(cache.peek('a')).toBeUndefined();
    expect(cache.peek('b')).toBe('another');
  });

  it('only reuses a live scoped folder and tears it down on withdrawal or idle timeout', () => {
    vi.useFakeTimers();
    try {
      const pool = new IdleLinks();
      const link = { controller: new AbortController(), client: {} as PersonalSession, caller: {} as Caller };
      pool.retain(new Set(['one']));
      pool.release('one', link);
      expect(pool.take('other')).toBeUndefined();
      expect(pool.take('one')?.client).toBe(link.client);
      pool.release('one', link);
      pool.retain(new Set());
      expect(link.controller.signal.aborted).toBe(true);
      const controller = new AbortController();
      pool.retain(new Set(['two']));
      pool.release('two', { ...link, controller });
      vi.advanceTimersByTime(61000);
      expect(controller.signal.aborted).toBe(true);
      expect(pool.take('two')).toBeUndefined();
    } finally { vi.useRealTimers(); }
  });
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

  it('aborts immediately but waits for all borrowed session and port handles before freeing them', async () => {
    vi.useFakeTimers();
    const controller = new AbortController();
    try {
      let done!: () => void;
      let stopPing!: () => void;
      let stopOpen!: () => void;
      const port = { write: () => new Promise<void>(resolve => { done = resolve; }), free: vi.fn() };
      const session = {
        ping: () => new Promise<void>(resolve => { stopPing = resolve; }),
        open: vi.fn().mockResolvedValueOnce(port).mockImplementationOnce(() =>
          new Promise((_, reject) => { stopOpen = () => reject(new Error('closed')); })),
        free: vi.fn(),
      };
      const client = channels(session as unknown as Session, controller);
      const chat = expect(client.chat({})).rejects.toThrow('disconnected');
      const files = expect(client.files({})).rejects.toThrow('disconnected');
      await vi.advanceTimersByTimeAsync(10000);
      controller.abort();
      await Promise.all([chat, files]);
      expect(port.free).not.toHaveBeenCalled();
      expect(session.free).not.toHaveBeenCalled();
      done();
      stopPing();
      await vi.advanceTimersByTimeAsync(0);
      expect(port.free).toHaveBeenCalledOnce();
      expect(session.free).not.toHaveBeenCalled();
      stopOpen();
      await vi.advanceTimersByTimeAsync(0);
      expect(session.free).toHaveBeenCalledOnce();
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
    const result = await readDirectory(new PersonalSession({ chat, files: vi.fn() } as ServerChannel));
    expect(chat.mock.calls[1][0]).toMatchObject({ offset: 1, revision: 'rev' });
    expect(result.sessions).toEqual([{ id: 's', projectId: 'p' }]);
  });

  it('rejects changed directories and never falls back on permission errors', async () => {
    const chat = vi.fn()
      .mockResolvedValueOnce({ next: 1, directory: { projects: [], revision: 'one', sessions: [{ id: 's' }] } })
      .mockResolvedValueOnce({ next: 0, directory: { projects: [], revision: 'two', sessions: [{ id: 't' }] } })
      .mockRejectedValueOnce(new Error('permission_denied'));
    const client = new PersonalSession({ chat, files: vi.fn() } as ServerChannel);
    await expect(readDirectory(client)).rejects.toThrow('invalid_page');
    await expect(readDirectory(client)).rejects.toThrow('permission_denied');
    expect(chat).toHaveBeenCalledTimes(3);
  });

  it('queries a receipt once instead of resending and rejects another session’s receipt', async () => {
    const chat = vi.fn().mockRejectedValueOnce(new Error('timeout'))
      .mockResolvedValueOnce({ run: { sessionId: 'wrong', requestId: 'key' } });
    const turn = { sessionId: 's', requestId: 'key', parts: [] };
    await expect(submit(new PersonalSession({ chat, files: vi.fn() } as ServerChannel), turn)).rejects.toThrow('outcome_unknown');
    expect(chat.mock.calls).toEqual([
      [{ op: 'submit', turn }, 's'], [{ op: 'receipt', request_id: 'key' }, 's'],
    ]);
  });
});

describe('personal application actions through the production WebAssembly module', () => {
  it('uses the common folder rules before entering an SSH channel', async () => {
    const files = vi.fn().mockResolvedValue({ content_base64: btoa('Text') });
    const client = new PersonalSession({ files, chat: vi.fn() });
    await expect(client.readPreview('../other/project', 128)).rejects.toThrow('invalid_path');
    await expect(client.listFiles('.git')).rejects.toThrow('invalid_path');
    expect(files).not.toHaveBeenCalled();
    await expect(client.readPreview('notes/hello', 128)).resolves.toBe('Text');
    expect(files).toHaveBeenCalledWith({ action: 'read', path: 'notes/hello' });
  });

  it('requires a saved conversation for run control and never replays a failed decision', async () => {
    const chat = vi.fn().mockRejectedValue(new Error('timeout'));
    const client = new PersonalSession({ chat, files: vi.fn() });
    await expect(client.stop('', 'run')).rejects.toThrow('invalid_target');
    await expect(client.decide('session', 'run', 'call', false)).rejects.toThrow('timeout');
    expect(chat).toHaveBeenCalledTimes(1);
    expect(chat).toHaveBeenCalledWith({
      op: 'control', run_id: 'run',
      action: { action: 'resolve_approval', call_id: 'call', decision_id: expect.any(String), allow: false },
    }, 'session');
  });
});
