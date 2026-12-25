import { afterEach, describe, expect, it, vi } from 'vitest';
import { viewer, screenFailure } from '@/features/ade/personal/screenViewer';

function connect() {
  const controller = new AbortController();
  const send = vi.fn();
  const close = vi.fn();
  const addIceCandidate = vi.fn();
  const input = vi.fn();
  const fail = vi.fn();
  const dc = { readyState: 'open', send: vi.fn(), onopen() {}, onclose() {} };
  const pc = {
    connectionState: 'connecting', onconnectionstatechange() {},
    addTransceiver: vi.fn(), createDataChannel: () => dc,
    createOffer: async () => ({ sdp: 'offer' }), setLocalDescription: vi.fn(),
    setRemoteDescription: vi.fn(), addIceCandidate, close,
    onicecandidate: (_: { candidate: { type: string; candidate: string } }) => {},
  };
  vi.stubGlobal('RTCPeerConnection', class {
    constructor(config: RTCConfiguration) {
      expect(config.iceTransportPolicy).toBe('relay');
      Object.assign(this, pc);
      return pc;
    }
  });
  const socket = { send, readyState: WebSocket.OPEN } as unknown as WebSocket;
  const receive = viewer(socket, {} as HTMLVideoElement, controller.signal, '', {
    stage: vi.fn(), blocked: vi.fn(), fail, input,
  });
  const sent = () => send.mock.calls.map(([value]) => JSON.parse(value));
  const start = () => receive({ type: 'session', ice_servers: [{ urls: 'turns:example.invalid' }] });
  return { receive, sent, start, pc, controller, input, dc, fail };
}

describe('personal screen admission and relay startup', () => {
  afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

  it('defaults to viewing without a grant, offers before relay ICE and queues early remote ICE', async () => {
    const { receive, sent, start, pc, controller } = connect();
    await receive({ type: 'displays', ticket: 'token', displays: [{ id: 'one' }] });
    expect(sent()).toEqual([{ type: 'select', ticket: 'token', display: 'one', control: false }]);
    await start();
    pc.onicecandidate({ candidate: { type: 'host', candidate: 'local' } });
    expect(sent()).toHaveLength(1);
    pc.onicecandidate({ candidate: { type: 'relay', candidate: 'relayed' } });
    expect(sent().slice(1)).toEqual([{ type: 'offer', sdp: 'offer' }, { type: 'ice', candidate: 'relayed' }]);
    await receive({ type: 'ice', candidate: 'remote' });
    expect(pc.addIceCandidate).not.toHaveBeenCalled();
    await receive({ type: 'answer', sdp: 'answer' });
    expect(pc.addIceCandidate).toHaveBeenCalledWith(expect.objectContaining({ candidate: 'remote' }));
    controller.abort();
    expect(pc.close).toHaveBeenCalledOnce();
  });

  it('negotiates only the granted capability and leaves control off until explicit activation', async () => {
    const { receive, sent, start, pc, controller, input, dc, fail } = connect();
    await receive({ type: 'displays', ticket: 'token', control: true, displays: [{ id: 'one' }] });
    expect(sent()).toEqual([{ type: 'select', ticket: 'token', display: 'one', control: true }]);
    await start();
    dc.onopen();
    expect(input).not.toHaveBeenCalled();
    pc.connectionState = 'connected';
    pc.onconnectionstatechange();
    expect(input).toHaveBeenLastCalledWith(dc);
    expect(dc.send.mock.calls.every(([frame]) => JSON.parse(frame).t === 'pli')).toBe(true);
    pc.connectionState = 'disconnected';
    pc.onconnectionstatechange();
    expect(input).toHaveBeenLastCalledWith(undefined);
    pc.connectionState = 'connected';
    pc.onconnectionstatechange();
    expect(input).toHaveBeenLastCalledWith(dc);
    dc.onclose();
    expect(fail).toHaveBeenCalledWith('closed');
    controller.abort();
    dc.onopen();
    expect(input).toHaveBeenLastCalledWith(undefined);
  });

  it.each([false, undefined, 'true', 1])('requires an explicit boolean grant, received %s', async value => {
    const { receive, sent, start, pc, controller, input, dc } = connect();
    await receive({ type: 'displays', ticket: 'token', control: value as boolean, displays: [{ id: 'one' }] });
    expect(sent()[0].control).toBe(false);
    await start();
    pc.connectionState = 'connected';
    dc.onopen();
    expect(input.mock.calls).toEqual([[null]]);
    controller.abort();
  });

  it('honours a server downgrade to view only at session admission', async () => {
    const { receive, pc, controller, input, dc } = connect();
    await receive({ type: 'displays', ticket: 'token', control: true, displays: [{ id: 'one' }] });
    await receive({ type: 'session', ice_servers: [{ urls: 'turns:example.invalid' }], control: false });
    pc.connectionState = 'connected';
    dc.onopen();
    expect(input.mock.calls).toEqual([[null]]);
    controller.abort();
  });

  it('gives slow DNS a head start within the native offer deadline and cancels on drawer close', async () => {
    vi.useFakeTimers();
    const first = connect();
    await first.start();
    first.controller.abort();
    const second = connect();
    await second.start();
    vi.advanceTimersByTime(10000);
    expect(first.sent()).toHaveLength(0);
    expect(second.sent()).toEqual([{ type: 'offer', sdp: 'offer' }]);
    second.controller.abort();
  });

  it('distinguishes host settings, an occupied viewer and missing displays', async () => {
    expect(screenFailure('disabled')).toBe('device.screenDisabled');
    expect(screenFailure('busy')).toBe('device.screenBusy');
    const { receive } = connect();
    await expect(receive({ type: 'displays', ticket: 'token', displays: [] })).rejects.toThrow('no_desktop');
  });
});
