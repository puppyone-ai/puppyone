import type { Port, Session } from '@/packages/host-wasm/host_core';
import { certificate, hostSocket, type Caller } from './identity';

type Reply = { resolve: (result: unknown) => void; reject: (error: Error) => void };
type Frame = { id: number; result?: unknown; error?: string | { code?: string; kind?: string } };

export class RpcChannel {
  private sequence = 0;
  private pending = new Map<number, Reply>();
  private decoder = new TextDecoder('utf-8', { fatal: true });
  private text = '';
  private closed = false;
  private port: Promise<Port>;

  constructor(session: Session, private files: boolean, signal: AbortSignal) {
    signal.throwIfAborted();
    signal.addEventListener('abort', () => this.close(), { once: true });
    this.port = session.open(files, (bytes: Uint8Array) => this.receive(bytes));
  }

  private close() {
    if (this.closed) return;
    this.closed = true;
    for (const reply of this.pending.values()) reply.reject(new Error('disconnected'));
    this.pending.clear();
    void this.port.then(port => port.free(), () => {});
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
        const reply = this.pending.get(frame.id);
        if (!reply) continue; // pushes and expired requests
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

  request<T>(request: object, workspace?: string): Promise<T> {
    if (this.closed || this.pending.size >= 16) return Promise.reject(new Error('unavailable'));
    const id = ++this.sequence;
    const frame = this.files ? { id, op: 'request', request } : { id, workspace_session: workspace, request };
    const data = new TextEncoder().encode(JSON.stringify(frame) + '\n');
    const operation = new Promise<unknown>((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      void this.port.then(port => {
        if (this.pending.has(id)) return port.write(data);
      }).catch(reject);
    });
    // Match the native Host client for slow runtime discovery. Leave interactive
    // requests on the shorter deadline, including the submit receipt path.
    const discovery = !this.files && 'op' in request && request.op === 'capabilities';
    const timer = setTimeout(() => this.pending.get(id)?.reject(new Error('timeout')), discovery ? 60000 : 25000);
    return operation.finally(() => {
      clearTimeout(timer);
      this.pending.delete(id);
    }) as Promise<T>;
  }
}

export interface HostConnection {
  chat: <T>(request: object, workspace?: string) => Promise<T>;
  files: <T>(request: object) => Promise<T>;
}

// A Host times out idle SSH sessions after 35s. Use the same cadence as
// desktop, with at most one ping outstanding. No chat or file RPC is replayed.
export function keepAlive(session: Pick<Session, 'ping'>, controller: AbortController) {
  const { signal } = controller;
  let pending = false;
  let deadline: ReturnType<typeof setTimeout> | undefined;
  const timer = setInterval(() => {
    if (pending) return;
    pending = true;
    deadline = setTimeout(() => controller.abort(), 20000);
    void session.ping().then(() => {
      clearTimeout(deadline);
      pending = false;
    }, () => controller.abort());
  }, 10000);
  signal.addEventListener('abort', () => {
    clearInterval(timer);
    clearTimeout(deadline);
  }, { once: true });
}

function channels(session: Session, controller: AbortController): HostConnection {
  const { signal } = controller;
  let chat: RpcChannel | undefined;
  let catalog: RpcChannel | undefined;
  let files: RpcChannel | undefined;
  keepAlive(session, controller);
  signal.addEventListener('abort', () => session.free(), { once: true });
  return {
    // Adapter discovery may take a minute. Use another subsystem on the same
    // authenticated SSH session so reads and sends never queue behind it.
    chat: (request, workspace) => {
      if ('op' in request && request.op === 'capabilities') {
        return (catalog ??= new RpcChannel(session, false, signal)).request(request);
      }
      return (chat ??= new RpcChannel(session, false, signal)).request(request, workspace);
    },
    files: request => (files ??= new RpcChannel(session, true, signal)).request(request),
  };
}

async function loadBindings() {
  const wasm = await import('@/packages/host-wasm/host_core');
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
    void tunnel.receive(new Uint8Array()).catch(() => {}).finally(() => tunnel.free());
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
          void tunnel.receive(new Uint8Array(event.data)).catch(() => controller.abort());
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
  const session = await tunnel.connect(folder, issued.certificate, issued.host_key);
  if (signal.aborted) {
    session.free();
    throw new Error('disconnected');
  }
  return channels(session, controller);
}

export async function connectHost(caller: Caller, registration: string, folder: string, controller: AbortController) {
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
