import { agentMessage } from '@/client/bindings/personal';
import type { Port, Session } from '@/packages/ssh-wasm/ssh_core';
import { certificate, hostSocket, type Caller } from '@/client/cloud_access/computerIdentity';
import type { Run, RunEvent } from '@/client/application/personal/runTypes';

type Reply = { resolve: (result: unknown) => void; reject: (error: Error) => void };
type Push = { subscription_id: string } & (
  { type: 'run_events'; events: RunEvent[] } | { type: 'subscription_closed'; reason?: string }
);
type Frame = { id: number; push?: Push; result?: unknown; error?: string | { code?: string; kind?: string } };
type Listener = { events: (events: RunEvent[]) => void; closed: (reason: string) => void };

// wasm-bindgen keeps &self borrowed until each async method settles. Abort
// closes the socket and rejects callers immediately. Only destruction of the
// borrowed handle must wait, including when the underlying operation rejects.
const borrows = new WeakMap<object, Set<Promise<unknown>>>();

function track<T>(handle: object, call: Promise<T>): Promise<T> {
  let pending = borrows.get(handle);
  if (!pending) {
    pending = new Set();
    borrows.set(handle, pending);
  }
  pending.add(call);
  const done = () => pending.delete(call);
  void call.then(done, done);
  return call;
}

function dispose(handle: { free(): void }) {
  const pending = borrows.get(handle);
  if (pending?.size) void Promise.allSettled(pending).then(() => handle.free());
  else handle.free();
}

export class RpcChannel {
  private sequence = 0;
  private pending = new Map<number, Reply>();
  private listeners = new Map<string, Listener>();
  private decoder = new TextDecoder('utf-8', { fatal: true });
  private text = '';
  private closed = false;
  private port: Promise<Port>;

  constructor(session: Session, private files: boolean, signal: AbortSignal) {
    signal.throwIfAborted();
    signal.addEventListener('abort', () => this.close(), { once: true });
    this.port = track(session, session.open(files, (bytes: Uint8Array) => this.receive(bytes)));
  }

  private close() {
    if (this.closed) return;
    this.closed = true;
    for (const reply of this.pending.values()) reply.reject(new Error('disconnected'));
    this.pending.clear();
    for (const listener of this.listeners.values()) listener.closed('disconnected');
    this.listeners.clear();
    void this.port.then(dispose, () => {});
  }

  private dispatch(push: Push) {
    const listener = this.listeners.get(push.subscription_id);
    if (!listener) return;
    if (push.type === 'run_events' && Array.isArray(push.events)) listener.events(push.events);
    if (push.type === 'subscription_closed') {
      this.listeners.delete(push.subscription_id);
      listener.closed(push.reason ?? 'closed');
    }
  }

  private receive(bytes: Uint8Array) {
    if (this.closed) return;
    if (!bytes.length) return this.close();
    try {
      const lines = this.decoder.decode(bytes, { stream: true }).split('\n');
      lines[0] = this.text + lines[0];
      this.text = lines.pop()!;
      if (this.text.length > (this.files ? 12 : 32) * 1024 * 1024) throw new Error('too_large');
      for (const line of lines) {
        const frame: Frame = JSON.parse(line);
        if (frame.id === 0) {
          if (frame.push) this.dispatch(frame.push);
          continue;
        }
        const reply = this.pending.get(frame.id);
        if (!reply) {
          // A timed-out subscribe can still be accepted on the Server.
          const late = frame.result as { kind?: string; subscription_id?: string } | undefined;
          if (!this.files && late?.kind === 'subscribed' && late.subscription_id && !this.listeners.has(late.subscription_id)) {
            void this.request(agentMessage({ kind: 'unwatch', subscription: late.subscription_id }).request).catch(() => {});
          }
          continue;
        }
        this.pending.delete(frame.id);
        const error = frame.error;
        if (error) reply.reject(new Error(typeof error === 'string' ? error : error.code ?? error.kind ?? 'request'));
        else if (frame.result == null) reply.reject(new Error('invalid_response'));
        else reply.resolve(frame.result);
      }
    } catch {
      this.close();
    }
  }

  subscribe(run: Run, listener: Listener) {
    let id: string | undefined;
    let cancelled = false;
    const unsubscribe = () => {
      if (!id || !this.listeners.delete(id)) return;
      void this.request(agentMessage({ kind: 'unwatch', subscription: id, session: run.sessionId }).request, run.sessionId).catch(() => {});
    };
    const { request, workspace } = agentMessage({
      kind: 'watch', run: run.id, session: run.sessionId, after: run.sequence ?? 0,
    });
    // The ack and the first delta may share a single SSH read. Bind the
    // handler synchronously while decoding the ack, before the next line.
    void this.request<{ kind: string; subscription_id: string }>(request, workspace, result => {
      if (result.kind !== 'subscribed' || !result.subscription_id) {
        if (!cancelled) listener.closed('unsupported');
        return;
      }
      id = result.subscription_id;
      this.listeners.set(id, listener);
      if (cancelled) unsubscribe();
    }).catch(error => { if (!cancelled) listener.closed(error.message); });
    return () => { cancelled = true; unsubscribe(); };
  }

  request<T>(request: object, workspace?: string, accept?: (result: T) => void): Promise<T> {
    if (this.closed || this.pending.size >= 16) return Promise.reject(new Error('unavailable'));
    const id = ++this.sequence;
    const frame = this.files ? { id, op: 'request', request } : { id, workspace_session: workspace, request };
    const data = new TextEncoder().encode(JSON.stringify(frame) + '\n');
    const operation = new Promise<unknown>((resolve, reject) => {
      this.pending.set(id, { resolve: result => { accept?.(result as T); resolve(result); }, reject });
      void this.port.then(port => {
        if (this.pending.has(id)) return track(port, port.write(data));
      }).catch(reject);
    });
    // Match the native Server Access for slow runtime discovery. Leave interactive
    // requests on the shorter deadline, including the submit receipt path.
    const discovery = !this.files && 'op' in request && request.op === 'capabilities';
    const timer = setTimeout(() => this.pending.get(id)?.reject(new Error('timeout')), discovery ? 60000 : 25000);
    return operation.finally(() => {
      clearTimeout(timer);
      this.pending.delete(id);
    }) as Promise<T>;
  }
}

export interface ServerChannel {
  chat: <T>(request: object, workspace?: string) => Promise<T>;
  subscribe?: (run: Run, listener: Listener) => () => void;
  files: <T>(request: object) => Promise<T>;
}

// A Server times out idle SSH sessions after 35s. Use the same cadence as
// desktop, with at most one ping outstanding. No chat or file RPC is replayed.
export function keepAlive(session: Pick<Session, 'ping'>, controller: AbortController) {
  const { signal } = controller;
  let pending = false;
  let deadline: ReturnType<typeof setTimeout> | undefined;
  const timer = setInterval(() => {
    if (pending) return;
    pending = true;
    deadline = setTimeout(() => controller.abort(), 20000);
    void track(session, session.ping()).then(() => {
      clearTimeout(deadline);
      pending = false;
    }, () => controller.abort());
  }, 10000);
  signal.addEventListener('abort', () => {
    clearInterval(timer);
    clearTimeout(deadline);
  }, { once: true });
}

export function channels(session: Session, controller: AbortController): ServerChannel {
  const { signal } = controller;
  let chat: RpcChannel | undefined;
  let catalog: RpcChannel | undefined;
  let files: RpcChannel | undefined;
  keepAlive(session, controller);
  signal.addEventListener('abort', () => dispose(session), { once: true });
  return {
    // Adapter discovery may take a minute. Use another subsystem on the same
    // authenticated SSH session so reads and sends never queue behind it.
    chat: (request, workspace) => {
      if ('op' in request && request.op === 'capabilities') {
        return (catalog ??= new RpcChannel(session, false, signal)).request(request);
      }
      return (chat ??= new RpcChannel(session, false, signal)).request(request, workspace);
    },
    subscribe: (run, listener) => (chat ??= new RpcChannel(session, false, signal)).subscribe(run, listener),
    files: request => (files ??= new RpcChannel(session, true, signal)).request(request),
  };
}

async function loadBindings() {
  const wasm = await import('@/packages/ssh-wasm/ssh_core');
  await wasm.default();
  return wasm;
}

async function start(caller: Caller, registration: string, folder: string, controller: AbortController) {
  const { signal } = controller;
  const { Tunnel } = await loadBindings();
  signal.throwIfAborted();
  let socket: WebSocket | undefined;
  const tunnel = new Tunnel((data: Uint8Array<ArrayBuffer>) => {
    if (!data.length || socket?.readyState !== WebSocket.OPEN || socket.bufferedAmount > 16 * 1024 * 1024) {
      controller.abort();
    } else socket.send(data);
  });
  signal.addEventListener('abort', () => {
    void track(tunnel, tunnel.receive(new Uint8Array())).catch(() => {});
    dispose(tunnel);
  }, { once: true });
  // The signed folder relay and the short-lived SSH certificate have
  // independent proofs. Start both now, but authenticate SSH only when
  // both have succeeded. An early SSH banner goes into the WASM duplex.
  const open = async () => {
    socket = await hostSocket(caller, 'tunnel', folder, signal);
    signal.throwIfAborted();
    const ws = socket;
    return new Promise<void>((resolve, reject) => {
      let ready = false;
      ws.onclose = () => controller.abort();
      ws.onerror = () => controller.abort();
      signal.addEventListener('abort', () => reject(new Error('disconnected')), { once: true });
      ws.onmessage = event => {
        if (signal.aborted) return;
        if (ready && event.data instanceof ArrayBuffer) {
          void track(tunnel, tunnel.receive(new Uint8Array(event.data))).catch(() => controller.abort());
          return;
        }
        try {
          const frame = JSON.parse(event.data);
          if (ready || frame.type !== 'ready') throw new Error(frame.code || 'unavailable');
          ready = true;
          resolve();
        } catch (error) {
          reject(error);
          controller.abort();
        }
      };
    });
  };
  const [issued] = await Promise.all([certificate(caller, registration, tunnel.public_key(), signal), open()]);
  signal.throwIfAborted();
  const session = await track(tunnel, tunnel.connect(folder, issued.certificate, issued.host_key));
  if (signal.aborted) {
    session.free();
    throw new Error('disconnected');
  }
  return channels(session, controller);
}

export async function connectServer(caller: Caller, registration: string, folder: string, controller: AbortController) {
  const timer = setTimeout(() => controller.abort(), 30000);
  try {
    return await start(caller, registration, folder, controller);
  } catch (error) {
    controller.abort();
    throw error;
  } finally {
    clearTimeout(timer);
  }
}
