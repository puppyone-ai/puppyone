import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RfbWebSocketClient } from '@/client/server_access/screen/rfbClient';

const ticketSocket = vi.hoisted(() => vi.fn());
vi.mock('@/client/server_access/api', () => ({ ticketSocket }));

function open() {
  const socket = {
    readyState: WebSocket.OPEN, send: vi.fn(), close: vi.fn(),
    onopen: null as (() => void) | null,
    onmessage: null as ((event: { data: ArrayBuffer }) => void) | null,
    onclose: null as ((event: { code: number }) => void) | null,
  };
  ticketSocket.mockReturnValueOnce(socket);
  const callbacks = { onConnected: vi.fn(), onFrame: vi.fn(), onDisconnected: vi.fn() };
  const client = new RfbWebSocketClient('p1', {
    ticket: 'single-use', protocol: 'puppyone.screen.v1', ticket_protocol_prefix: 'puppyone.screen.ticket.',
    transport: 'vnc', expires_at: 1,
  }, callbacks);
  socket.onopen!();
  const send = (...bytes: number[]) => socket.onmessage!({ data: new Uint8Array(bytes).buffer });
  const greeting = Array.from(new TextEncoder().encode('RFB 003.008\n'));
  async function handshake() {
    send(...greeting, 1, 1, 0, 0, 0, 0, 0, 1, 0, 1, ...Array(20).fill(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(callbacks.onConnected).toHaveBeenCalledWith(1, 1);
  }
  return { socket, callbacks, client, handshake, greeting, send };
}

describe('RFB first-picture deadline', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => vi.useRealTimers());

  it('ends a handshaken but silent connection exactly once', async () => {
    const { callbacks, socket, handshake } = open();
    await handshake();
    await vi.advanceTimersByTimeAsync(12_000);
    expect(callbacks.onDisconnected).toHaveBeenCalledExactlyOnceWith('RFB timeout', false);
    expect(socket.close).toHaveBeenCalledTimes(1);
    socket.onclose!({ code: 1000 });
    expect(callbacks.onDisconnected).toHaveBeenCalledTimes(1);
  });

  it('keeps a static desktop after a single raw pixel update and clears deadlines on leave', async () => {
    const { callbacks, client, handshake, send } = open();
    await handshake();
    send(0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 78, 80, 88, 0);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(callbacks.onFrame).toHaveBeenCalledTimes(1);
    expect(callbacks.onDisconnected).not.toHaveBeenCalled();
    client.close();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('releases the decoder on handshake denial and marks the failure terminal', async () => {
    const { callbacks, socket, greeting, send } = open();
    send(...greeting, 0, 0, 0, 0, 0);
    await vi.advanceTimersByTimeAsync(0);
    expect(socket.close).toHaveBeenCalledTimes(1);
    expect(callbacks.onDisconnected).toHaveBeenCalledExactlyOnceWith('RFB authentication rejected', true);
    expect(vi.getTimerCount()).toBe(0);
  });
});
