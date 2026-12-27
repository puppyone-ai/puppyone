import { afterEach, describe, expect, it, vi } from 'vitest';
import { screenFailure } from '@/features/ade/personal/screenStatus';
import { viewer } from '@/client/server_access/screen/personal';

function connect(display = '', parent?: string, allowControl = true) {
  const opened = vi.fn();
  const controller = new AbortController();
  const send = vi.fn();
  const close = vi.fn();
  const addIceCandidate = vi.fn();
  const input = vi.fn();
  const fail = vi.fn();
  const dc = { readyState: 'open', send: vi.fn(), onopen() {}, onclose() {} };
  const pc = {
    connectionState: 'connecting', onconnectionstatechange() {}, ontrack(_event: { streams: object[] }) {},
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
  const playing = vi.fn();
  const video = {
    videoWidth: 1920, videoHeight: 1080, readyState: 4, // stale dimensions from a previous display
    srcObject: null as object | null, play: vi.fn(async () => {}),
    requestVideoFrameCallback: vi.fn((_frame: () => void) => 17), cancelVideoFrameCallback: vi.fn(),
  };
  const track = () => pc.ontrack({ streams: [{}] });
  const socket = { send, readyState: WebSocket.OPEN } as unknown as WebSocket;
  const receive = viewer(socket, video as unknown as HTMLVideoElement, controller.signal, display, {
    opened, parent, allowControl, playing,
    stage: vi.fn(), blocked: vi.fn(), fail, input,
  });
  const sent = () => send.mock.calls.map(([value]) => JSON.parse(value));
  const start = () => receive({ type: 'session', ice_servers: [{ urls: 'turns:example.invalid' }] });
  return { receive, sent, start, pc, controller, input, dc, fail, opened, video, track, playing };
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

  it('ignores old dimensions and requests recovery until this track presents its own picture', async () => {
    vi.useFakeTimers();
    const c = connect();
    await c.receive({ type: 'displays', ticket: 'token', displays: [{ id: 'one' }] });
    await c.start();
    c.dc.onopen();
    expect(c.video.requestVideoFrameCallback).not.toHaveBeenCalled();
    c.track();
    await vi.advanceTimersByTimeAsync(410);
    expect(c.playing).not.toHaveBeenCalled();
    expect(c.dc.send).toHaveBeenCalledWith('{"t":"pli"}');
    const frame = c.video.requestVideoFrameCallback.mock.calls[0][0];
    frame();
    frame();
    expect(c.playing).toHaveBeenCalledOnce();
    c.controller.abort();
  });

  it.each([true, false])('cancels recovery only after a live first picture or teardown (aborted=%s)', async aborted => {
    vi.useFakeTimers();
    const c = connect();
    await c.receive({ type: 'displays', ticket: 'token', displays: [{ id: 'one' }] });
    await c.start();
    c.dc.onopen();
    c.track();
    const frame = c.video.requestVideoFrameCallback.mock.calls[0][0];
    if (aborted) {
      c.controller.abort();
      expect(c.video.cancelVideoFrameCallback).toHaveBeenCalledWith(17);
    }
    frame();
    await vi.advanceTimersByTimeAsync(410);
    expect(c.playing).toHaveBeenCalledTimes(aborted ? 0 : 1);
    expect(c.dc.send).not.toHaveBeenCalled();
    c.controller.abort();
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

  it('keeps a client rollout restriction even if a remote offers control', async () => {
    const c = connect('', undefined, false);
    await c.receive({ type: 'displays', ticket: 'token', control: true, displays: [{ id: 'one' }] });
    expect(c.sent()[0].control).toBe(false);
    await c.receive({ type: 'session', ice_servers: [{ urls: 'turns:example.invalid' }], control: true });
    c.pc.connectionState = 'connected';
    c.dc.onopen();
    expect(c.input.mock.calls).toEqual([[null]]);
    c.controller.abort();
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
    await first.receive({ type: 'displays', ticket: 'token', displays: [{ id: 'one' }] });
    await first.start();
    first.controller.abort();
    const second = connect();
    await second.receive({ type: 'displays', ticket: 'token', displays: [{ id: 'one' }] });
    await second.start();
    vi.advanceTimersByTime(10000);
    expect(first.sent()).toHaveLength(1);
    expect(second.sent().slice(1)).toEqual([{ type: 'offer', sdp: 'offer' }]);
    second.controller.abort();
  });

  it('distinguishes host settings, an occupied viewer and missing displays', async () => {
    expect(screenFailure('disabled')).toBe('device.screenDisabled');
    expect(screenFailure('busy')).toBe('device.screenBusy');
    const { receive } = connect();
    await expect(receive({ type: 'displays', ticket: 'token', displays: [] })).rejects.toThrow('no_desktop');
  });
});

describe('subscriptions on an authenticated screen session', () => {
  afterEach(() => vi.unstubAllGlobals());
  const hello = { type: 'displays' as const, ticket: 'fresh', control: true,
    displays: [{ id: 'a' }, { id: 'b' }], max_displays: 4 };
  const session = { type: 'session' as const, ice_servers: [{ urls: 'turn:example.invalid' }] };

  it('rejects a STUN-only grant before constructing a connection', async () => {
    const c = connect();
    await c.receive(hello);
    await expect(c.receive({ ...session, ice_servers: [{ urls: 'stun:example.invalid' }] }))
      .rejects.toThrow('relay');
    expect(c.pc.addTransceiver).not.toHaveBeenCalled();
    c.controller.abort();
  });

  it('never switches to the first screen if a selected monitor disappears', async () => {
    const c = connect('missing');
    await expect(c.receive(hello)).rejects.toThrow('no_desktop');
    expect(c.sent()).toEqual([]);
    await expect(c.receive({ ...hello, displays: [{ id: 'a' }, { id: 'a' }] })).rejects.toThrow();
    await expect(c.receive({ ...hello, displays: [{ id: ' ' }] })).rejects.toThrow();
    c.controller.abort();
  });

  it('requires the selected display and only exposes an acknowledged subscription', async () => {
    const c = connect('b');
    await c.receive(hello);
    expect(c.opened).not.toHaveBeenCalled();
    await expect(c.receive({ ...session, display: 'a' })).rejects.toThrow();
    await c.receive({ ...session, display: 'b', subscription: 'cf652e69-710c-41eb-855d-66551d6885c5' });
    expect(c.opened).toHaveBeenCalledWith({ id: 'cf652e69-710c-41eb-855d-66551d6885c5', display: 'b', previews: ['a'] });
    c.controller.abort();
  });

  it('does not fan out into more streams from an unbound or malformed receipt', async () => {
    for (const receipt of [
      { subscription: 'cf652e69-710c-41eb-855d-66551d6885c5' },
      { display: 'b', subscription: 'invalid' },
    ]) {
      const c = connect('b');
      await c.receive(hello);
      await c.receive({ ...session, ...receipt });
      expect(c.opened).not.toHaveBeenCalled();
      c.controller.abort();
    }
  });

  it('a preview explicitly selects view-only and cannot negotiate a control upgrade', async () => {
    const c = connect('b', 'primary');
    await c.receive(hello);
    expect(c.sent()).toEqual([{ type: 'select', ticket: 'fresh', display: 'b', parent: 'primary', control: false }]);
    await expect(c.receive({ ...session, control: true })).rejects.toThrow('disabled');
    await c.receive({ ...session, control: false, subscription: 'nested' });
    c.pc.connectionState = 'connected';
    c.dc.onopen();
    expect(c.input).toHaveBeenCalledWith(null);
    expect(c.input).not.toHaveBeenCalledWith(c.dc);
    expect(c.opened).not.toHaveBeenCalled();
    c.controller.abort();
  });

  it('does not attach previews on a legacy host or accept replayed offers', async () => {
    const c = connect('a', 'primary');
    await expect(c.receive({ ...hello, max_displays: undefined })).rejects.toThrow('disabled');
    expect(c.sent()).toEqual([]);
    c.controller.abort();
    const main = connect();
    await main.receive(hello);
    await expect(main.receive(hello)).rejects.toThrow('closed');
    main.controller.abort();
    await main.receive(session);
    expect(main.pc.addTransceiver).not.toHaveBeenCalled();
  });
});
