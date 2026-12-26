import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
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
  vi.stubGlobal('RTCPeerConnection', class {
    addTransceiver() {}
    createDataChannel() { return {}; }
    async createOffer() { return { sdp: 'sdp' }; }
    async setLocalDescription() {}
    close() {}
  });
  return {
    sockets,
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
});

it('adds only read-only previews, closes the group on switch, and keeps the fullscreen surface', async () => {
  const { sockets, receive } = prepare();
  const { container, rerender } = render(<PersonalScreen caller={caller} registration="mac" />);
  const surface = container.firstChild;
  await receive(0, inventory);
  await receive(0, { type: 'session', display: 'A', subscription: 'cf652e69-710c-41eb-855d-66551d6885c5', control: true,
    ice_servers: [{ urls: 'turn:relay' }] });
  const video = container.querySelector('video')!;
  Object.defineProperty(video, 'videoWidth', { value: 960 });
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
  Object.defineProperty(second, 'videoWidth', { value: 512 });
  fireEvent.playing(second);
  fireEvent.click(screen.getByRole('button', { name: 'device.focusDisplay 2' }));
  expect(container.firstChild).toBe(surface);
  expect(sockets.map(s => s.signal.aborted)).toEqual([true, true, false]);
  await receive(2, { ...inventory, displays: [{ id: 'A' }] });
  expect(sockets[2].socket.send).not.toHaveBeenCalled();
  expect(screen.getByRole('status').textContent).toContain('device.noDisplay');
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
