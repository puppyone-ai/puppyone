import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { retireLogin } from '@/client/bindings/loginLease';
import { PersonalScreen } from '@/features/ade/personal/PersonalScreen';
import { openServerRelay } from '@/client/application/personal/admission';

vi.mock('@/client/application/personal/admission', () => ({ openServerRelay: vi.fn() }));
vi.mock('@/features/ade/i18n', () => ({ useAdeI18n: () => ({ t: (key: string) => key }) }));
vi.mock('@/features/ade/drawer/DrawerHeader', () => ({ ScreenSizeButton: () => null }));
vi.mock('@/features/ade/personal/PersonalSkeleton', () => ({ PersonalSkeleton: () => null }));

const caller = { owner: 'user', clientId: 'browser', publicKey: '', privateKey: {} as CryptoKey };
const inventory = { type: 'displays', displays: [{ id: 'A' }, { id: 'B' }], max_displays: 2,
  ticket: 'ticket', control: true };
function prepare() {
  const sockets: { signal: AbortSignal; socket: WebSocket }[] = [];
  vi.mocked(openServerRelay).mockImplementation(async (_caller, _kind, _host, signal) => {
    const socket = { readyState: WebSocket.OPEN, send: vi.fn() } as unknown as WebSocket;
    sockets.push({ socket, signal });
    return socket;
  });
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
  const tracks: (() => void)[] = [];
  const channels: RTCDataChannel[] = [];
  vi.stubGlobal('RTCPeerConnection', class {
    connectionState = 'connected';
    ontrack?: (event: { streams: object[] }) => void;
    constructor() {
      tracks.push(() => this.ontrack!({ streams: [{}] }));
    }
    addTransceiver() {}
    createDataChannel() {
      const channel = { readyState: 'open', send: vi.fn() } as unknown as RTCDataChannel;
      channels.push(channel);
      return channel;
    }
    async createOffer() { return { sdp: 'sdp' }; }
    async setLocalDescription() {}
    close() {}
  });
  return {
    sockets, channels,
    track(index: number) { act(tracks[index]); },
    ready(index: number) {
      const channel = channels[index];
      act(() => channel.onopen!.call(channel, new Event('open')));
    },
    async receive(index: number, message: object) {
      await act(async () => {
        await Promise.resolve();
        const { socket } = sockets[index];
        socket.onmessage!.call(socket, new MessageEvent('message', { data: JSON.stringify(message) }));
      });
    },
  };
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it('adds only read-only previews, closes the group on switch, and keeps the fullscreen surface', async () => {
  const { sockets, receive, track } = prepare();
  const { container, rerender } = render(<PersonalScreen caller={caller} registration="mac" />);
  const surface = container.firstChild;
  await receive(0, inventory);
  await receive(0, { type: 'session', display: 'A', subscription: 'cf652e69-710c-41eb-855d-66551d6885c5', control: true,
    ice_servers: [{ urls: 'turn:relay' }] });
  const video = container.querySelector('video')!;
  Object.defineProperties(video, { videoWidth: { value: 960 }, videoHeight: { value: 540 } });
  track(0);
  fireEvent.playing(video);
  fireEvent.click(screen.getByRole('button', { name: 'device.allDisplays' }));
  await receive(1, { ...inventory, ticket: 'second' });
  expect(sockets[1].socket.send).toHaveBeenCalledWith(JSON.stringify({
    type: 'select', ticket: 'second', display: 'B', control: false, parent: 'cf652e69-710c-41eb-855d-66551d6885c5',
  }));
  expect(container.querySelectorAll('video')).toHaveLength(2);
  expect(screen.queryByRole('button', { name: 'device.focusDisplay 2' })).toBeNull();
  await receive(1, { type: 'session', display: 'B', control: false, ice_servers: [{ urls: 'turn:relay' }] });
  const second = container.querySelectorAll('video')[1];
  Object.defineProperties(second, { videoWidth: { value: 512 }, videoHeight: { value: 288 } });
  track(1);
  fireEvent.playing(second);
  fireEvent.click(screen.getByRole('button', { name: 'device.focusDisplay 2' }));
  expect(container.firstChild).toBe(surface);
  expect(sockets.map(s => s.signal.aborted)).toEqual([true, true, false]);
  await receive(2, { ...inventory, displays: [{ id: 'A' }] });
  expect(sockets[2].socket.send).not.toHaveBeenCalled();
  expect(screen.getByRole('status').textContent).toContain('device.displayDisconnected');
  rerender(<PersonalScreen caller={caller} registration="windows" />);
  await receive(3, inventory);
  expect(sockets[3].socket.send).toHaveBeenCalledWith(expect.stringContaining('"display":"A"'));
  expect(container.querySelectorAll('video')).toHaveLength(1);
});

it('bounds busy retries for a pinned display and stops when the viewer closes', async () => {
  vi.useFakeTimers();
  const { sockets, receive } = prepare();
  const { unmount } = render(<PersonalScreen caller={caller} registration="mac" />);
  await receive(0, inventory);
  fireEvent.change(screen.getByRole('combobox'), { target: { value: 'B' } });
  for (const index of [1, 2, 3]) {
    await receive(index, { type: 'error', code: 'busy' });
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  }
  expect(sockets).toHaveLength(4);
  expect(screen.getByRole('status').textContent).toContain('device.screenBusy');
  unmount();
  expect(sockets.every(s => s.signal.aborted)).toBe(true);
});

const admitted = { type: 'session', display: 'A', control: true, ice_servers: [{ urls: 'turn:relay' }] };

async function live() {
  vi.useFakeTimers();
  const view = prepare();
  const { container, unmount } = render(<PersonalScreen caller={caller} registration="mac" />);
  await view.receive(0, inventory);
  await view.receive(0, admitted);
  const video = container.querySelector('video')!;
  Object.defineProperties(video, { videoWidth: { value: 960 }, videoHeight: { value: 540 } });
  view.track(0);
  fireEvent.playing(video);
  expect(screen.queryByRole('status')).toBeNull();
  return {
    ...view, video, unmount,
    async close(index: number, code = 1000) {
      const { socket } = view.sockets[index];
      await act(async () => socket.onclose!.call(socket, new CloseEvent('close', { code })));
      expect(view.sockets[index].signal.aborted).toBe(true);
    },
    async advance() {
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    },
  };
}

it('rechecks a lost primary, leaves a sole replacement unselected, and waits for the user', async () => {
  const { sockets, receive, close, advance } = await live();
  await close(0);
  await advance();
  expect(sockets).toHaveLength(2);
  await receive(1, { ...inventory, displays: [{ id: 'B' }] });
  expect(sockets[1].socket.send).not.toHaveBeenCalled();
  expect(screen.getByRole('status').textContent).toContain('device.displayDisconnected');
  const menu = screen.getByRole('combobox') as HTMLSelectElement;
  expect(menu.value).toBe('');
  expect(menu.selectedOptions[0].disabled).toBe(true);
  expect(menu.selectedOptions[0].textContent).toBe('device.chooseDisplay');
  await advance();
  expect(sockets).toHaveLength(2);
  fireEvent.change(menu, { target: { value: 'B' } });
  await receive(2, { ...inventory, displays: [{ id: 'B' }] });
  expect(sockets[2].socket.send).toHaveBeenCalledWith(expect.stringContaining('"display":"B"'));
});

it('never changes display on reconnect, and limits attempts without a new decoded picture', async () => {
  const { sockets, receive, close, advance } = await live();
  for (const index of [1, 2, 3]) {
    await close(index - 1, 1006);
    await advance();
    expect(sockets).toHaveLength(index + 1);
    await receive(index, { ...inventory, displays: [{ id: 'B' }, { id: 'A' }] });
    expect(sockets[index].socket.send).toHaveBeenCalledWith(expect.stringContaining('"display":"A"'));
    await receive(index, admitted);
  }
  await close(3);
  await advance();
  expect(sockets).toHaveLength(4);
  expect(screen.getByRole('status').textContent).toContain('device.screenSignal');
});

it.each(['login', 'unmount', 'policy', 'offline', 'plan', 'disabled'] as const)(
  'does not reconnect after %s', async reason => {
    const { sockets, receive, close, advance, unmount } = await live();
    if (reason === 'disabled') await receive(0, { type: 'error', code: 'disabled' });
    else {
      const codes = { login: 1000, unmount: 1000, policy: 1008, offline: 4003, plan: 4402 };
      await close(0, codes[reason]);
    }
    if (reason === 'unmount') unmount();
    if (reason === 'login') act(retireLogin);
    await advance();
    expect(sockets).toHaveLength(1);
    expect(sockets[0].signal.aborted).toBe(true);
    if (reason !== 'unmount') {
      const labels = { login: 'device.denied', policy: 'device.denied', offline: 'device.offline',
        plan: 'device.paid', disabled: 'device.screenDisabled' };
      expect(screen.getByRole('status').textContent).toContain(labels[reason]);
    }
  },
);

it('drops stale alternatives when the new inventory is empty', async () => {
  const { receive, close, advance, sockets } = await live();
  await close(0);
  await advance();
  expect(sockets).toHaveLength(2);
  await receive(1, { ...inventory, displays: [] });
  expect(screen.queryByRole('combobox')).toBeNull();
  expect(screen.getByRole('status').textContent).toContain('device.noDisplay');
});

it('stops at admission failure, even after a live picture', async () => {
  const { sockets, close, advance } = await live();
  await close(0);
  vi.mocked(openServerRelay).mockRejectedValueOnce(new Error('no proof'));
  await advance();
  await advance();
  expect(sockets).toHaveLength(1);
  expect(screen.getByRole('status').textContent).toContain('device.screenSignal');
});

it('refreshes the primary only after an admitted transport fails', async () => {
  const { close, advance, receive, sockets } = await live();
  await close(0);
  await advance();
  expect(sockets).toHaveLength(2);
  await receive(1, inventory);
  await close(1);
  await advance();
  expect(sockets).toHaveLength(2);
});

it('cancels a pending busy retry on logout', async () => {
  vi.useFakeTimers();
  const { sockets, receive } = prepare();
  render(<PersonalScreen caller={caller} registration="mac" />);
  await receive(0, inventory);
  await receive(0, { type: 'error', code: 'busy' });
  act(retireLogin);
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  expect(sockets).toHaveLength(1);
  expect(sockets[0].signal.aborted).toBe(true);
});

it('discards the previous inventory when probing the desktop fails', async () => {
  const { receive, close, advance } = await live();
  await close(0);
  await advance();
  await receive(1, { type: 'error', code: 'no_desktop' });
  expect(screen.queryByRole('combobox')).toBeNull();
  expect(screen.getByRole('status').textContent).toContain('device.noDisplay');
});

it('releases control on loss and never restores it with the next grant or a stale input callback', async () => {
  const { receive, close, advance, ready, video, channels, track } = await live();
  ready(0);
  fireEvent.click(screen.getByRole('button', { name: 'dr.takeControl' }));
  const message = (enabled: boolean) => JSON.stringify({ t: 'control', enabled });
  expect(channels[0].send).toHaveBeenCalledWith(message(true));
  await close(0);
  expect(channels[0].send).toHaveBeenCalledWith(message(false));
  await advance();
  await receive(1, inventory);
  await receive(1, admitted);
  ready(1);
  expect(screen.queryByRole('button', { name: 'dr.takeControl' })).toBeNull();
  fireEvent.playing(video); // the old stream after admission is still insufficient
  expect(screen.queryByRole('button', { name: 'dr.takeControl' })).toBeNull();
  track(1);
  fireEvent.playing(video);
  ready(0);
  expect(screen.queryByRole('button', { name: 'dr.releaseControl' })).toBeNull();
  expect(channels[1].send).not.toHaveBeenCalledWith(message(true));
  fireEvent.click(screen.getByRole('button', { name: 'dr.takeControl' }));
  expect(channels[1].send).toHaveBeenCalledWith(message(true));
  act(retireLogin);
  expect(channels[1].send).toHaveBeenCalledWith(message(false));
  expect(screen.queryByRole('combobox')).toBeNull();
});

it('ignores a late video event until the new track has been attached', async () => {
  const { close, advance, receive, video, track } = await live();
  await close(0);
  await advance();
  fireEvent.playing(video);
  expect(screen.getByRole('status').textContent).toContain('device.connecting');
  await receive(1, inventory);
  await receive(1, admitted);
  fireEvent.playing(video);
  expect(screen.getByRole('status').textContent).toContain('device.relayConnecting');
  track(1);
  fireEvent.playing(video);
  expect(screen.queryByRole('status')).toBeNull();
});
