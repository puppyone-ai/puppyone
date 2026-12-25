import { domButtonBit, mapPointer, ScreenInputState, type RfbCommand } from '../screen/keys';
import { encodeInputCommand } from '../screen/webrtcClient';

type Command = Parameters<typeof encodeInputCommand>[0];
type Point = [number, number];

function bindPointer(video: HTMLVideoElement, signal: AbortSignal, state: ScreenInputState,
  { active, send, take, release }: {
    active: () => boolean; send: (command: RfbCommand) => void; take: () => void; release: () => void;
  }) {
  const at = (event: MouseEvent) => mapPointer(video.getBoundingClientRect(),
    event.clientX, event.clientY, video.videoWidth, video.videoHeight);
  const point = (pos: Point) => {
    state.lastPos = pos;
    send({ kind: 'pointer', mask: state.buttons, x: pos[0], y: pos[1] });
  };
  let move = 0;
  const cancelMove = () => {
    if (move) cancelAnimationFrame(move);
    move = 0;
  };
  signal.addEventListener('abort', cancelMove);
  let activateOnClick = false;
  video.addEventListener('click', event => {
    // An up event after Escape during a drag must not take control again.
    if (activateOnClick && !active() && event.button === 0 && at(event)) take();
    activateOnClick = false;
  }, { signal });
  video.addEventListener('pointerdown', event => {
    if (!event.isPrimary) return;
    const bit = domButtonBit(event.button);
    const pos = at(event);
    activateOnClick = !active() && bit === 1 && !!pos;
    if (!active() || !pos || !bit) return;
    event.preventDefault();
    cancelMove();
    video.setPointerCapture(event.pointerId);
    state.buttons |= bit;
    point(pos);
  }, { signal });
  video.addEventListener('pointermove', event => {
    if (!active() || !event.isPrimary) return;
    const pos = at(event);
    if (!pos) return;
    state.lastPos = pos;
    if (!move) move = requestAnimationFrame(() => {
      move = 0;
      if (active()) point(state.lastPos);
    });
  }, { signal });
  video.addEventListener('pointerup', event => {
    if (!active() || !event.isPrimary || !state.buttons) return;
    cancelMove();
    state.buttons = 0;
    point(at(event) ?? state.lastPos);
  }, { signal });
  video.addEventListener('pointercancel', release, { signal });
  video.addEventListener('lostpointercapture', () => { if (state.buttons) release(); }, { signal });
  video.addEventListener('contextmenu', event => {
    if (active()) event.preventDefault();
  }, { signal });
  video.addEventListener('wheel', event => {
    if (!active()) return;
    const pos = at(event);
    if (!pos) return;
    event.preventDefault();
    cancelMove();
    for (const command of state.wheel(event, pos)) send(command);
  }, { passive: false, signal });
  return cancelMove;
}

/** Bound to one granted, live video and one ordered WebRTC channel. No input
 * is retained for a later connection, display, or focus session. */
export function bindScreenControl(video: HTMLVideoElement, channel: RTCDataChannel,
  changed: (enabled: boolean) => void, failed: () => void) {
  const listeners = new AbortController();
  const { signal } = listeners;
  const state = new ScreenInputState();
  let enabled = false;
  let broken = false;
  const send = (command: Command) => {
    if (signal.aborted || broken) return false;
    try {
      if (channel.readyState !== 'open') throw new Error('closed');
      channel.send(encodeInputCommand(command));
      return true;
    } catch {
      broken = true;
      failed();
      return false;
    }
  };
  const take = () => {
    if (enabled || signal.aborted || document.hidden || !video.videoWidth || !video.videoHeight) return;
    video.focus({ preventScroll: true });
    if (document.activeElement !== video || !send({ kind: 'control', enabled: true })) return;
    enabled = true;
    changed(true);
  };
  const release = () => {
    if (!enabled) return;
    enabled = false;
    cancelMove();
    for (const command of state.releaseAll()) send(command);
    send({ kind: 'control', enabled: false });
    changed(false);
  };
  const cancelMove = bindPointer(video, signal, state, { active: () => enabled, send, take, release });
  const key = (event: KeyboardEvent) => {
    if (!enabled || event.metaKey || event.key === 'Meta' || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape' && !event.shiftKey && !event.ctrlKey && !event.altKey) return release();
    const commands = event.type === 'keydown' ? state.keyDown(event) : state.keyUp(event);
    for (const command of commands) send(command);
  };
  video.addEventListener('keydown', key, { signal });
  video.addEventListener('keyup', key, { signal });
  video.addEventListener('blur', release, { signal });
  video.addEventListener('pause', release, { signal });
  window.addEventListener('blur', release, { signal });
  window.addEventListener('pagehide', release, { signal });
  document.addEventListener('visibilitychange', () => { if (document.hidden) release(); }, { signal });
  document.addEventListener('fullscreenchange', release, { signal });
  return { take, release, dispose() { release(); listeners.abort(); } };
}
