import { loadClient, loadedClient } from '../../bindings/runtime';
import { openServerRelay } from '../personal/admission';
import { currentLogin } from '../../bindings/loginLease';
import type { Caller } from '../../cloud_access/computerIdentity';
import { attachViewer, type Callbacks } from '../../server_access/screen/personal';
import { bindScreenControl } from '../../server_access/screen/input';
import { newRecovery, type ScreenRecovery } from './playback';

export type { Display, Subscription } from '../../server_access/screen/personal';
export type { Caller };
export type ScreenControl = ReturnType<typeof bindScreenControl>;
export type ScreenMode = 'pending' | 'view' | 'ready' | 'active';
export type ScreenTarget = { caller: Caller; registration: string; allowControl?: boolean };
type Options = Omit<Callbacks, 'input' | 'allowControl'> & {
  control: (mode: ScreenMode, value?: ScreenControl) => void;
  playing: () => void;
};

const deadline = { signaling: 20000, relay: 65000, video: 15000 } as const;

/** One user selection and one login. Every attempt has a fresh proof, peer
 * and input grant. A reconnect may only open the same display, never a new
 * default after a topology change. Previews stop with their primary. */
export function openScreen(
  target: ScreenTarget, video: HTMLVideoElement, cancelled: AbortSignal, display: string, options: Options,
) {
  const lifetime = AbortSignal.any([cancelled, currentLogin()]);
  const { caller, registration, allowControl } = target;
  let pinned = display;
  let busyRetries = 0;
  let recovery: ScreenRecovery | undefined;
  let reconnect: ReturnType<typeof setTimeout> | undefined;
  lifetime.addEventListener('abort', () => {
    clearTimeout(reconnect);
    recovery?.free();
    if (!cancelled.aborted) {
      options.inventory?.([]);
      options.fail('denied');
    }
  }, { once: true });

  function start() {
    if (lifetime.aborted) return;
    const controller = new AbortController();
    const signal = AbortSignal.any([lifetime, controller.signal]);
    let admitted = false;
    let frame: number | undefined;
    let visible = false;
    let alternatives = false;
    let timer: ReturnType<typeof setTimeout>;
    let channel: RTCDataChannel | null | undefined;
    let control: ScreenControl | undefined;

    function fail(code: string) {
      if (signal.aborted) return;
      controller.abort();
      // Only an authenticated list of alternatives outlives a failed admission.
      if (!alternatives) options.inventory?.([]);
      let delay = 0;
      if (code === 'busy' && !visible) {
        // A display switch can arrive before the previous capture has closed.
        delay = loadedClient()?.display_retry_delay_ms(!!pinned, busyRetries++) ?? 0;
      } else if (admitted && !options.parent && (code === 'closed' || code === 'relay' || code === 'video')) {
        const attempt = (recovery ??= newRecovery())?.after_loss(visible);
        if (attempt) delay = attempt * 800;
      }
      if (delay) {
        options.stage('signaling');
        reconnect = setTimeout(start, delay);
        return;
      }
      options.fail(alternatives && code === 'no_desktop' ? 'display_disconnected' : code);
    }

    function input(next: typeof channel) {
      if (next === channel && control) return;
      control?.dispose();
      control = undefined;
      channel = next;
      if (signal.aborted) return;
      if (!visible || !next) {
        options.control(next === null ? 'view' : 'pending');
        return;
      }
      control = bindScreenControl(video, next, enabled => {
        if (!signal.aborted) options.control(enabled ? 'active' : 'ready', control);
      }, () => fail('closed'));
      options.control('ready', control);
    }

    function stage(key: keyof typeof deadline) {
      if (signal.aborted || visible) return;
      if (key === 'relay') {
        // Only listen for frames after this attempt's grant. A late playing
        // event from a retired stream must not reset the recovery budget.
        admitted = true;
        frame = video.requestVideoFrameCallback?.(playing);
        if (frame === undefined) video.onplaying = playing;
      }
      clearTimeout(timer);
      timer = setTimeout(() => fail(key), deadline[key]);
      options.stage(key);
    }

    function playing() {
      if (signal.aborted || visible || !video.videoWidth) return;
      clearTimeout(timer);
      busyRetries = 0;
      visible = true;
      input(channel);
      options.playing();
    }

    signal.addEventListener('abort', () => {
      clearTimeout(timer);
      if (frame !== undefined) video.cancelVideoFrameCallback(frame);
      video.onplaying = null;
      input(undefined);
      if (!cancelled.aborted) options.control('pending');
    }, { once: true });

    async function open() {
      if (!loadedClient()) await loadClient();
      signal.throwIfAborted();
      const ws = await openServerRelay(caller, 'screen', registration, signal);
      if (signal.aborted) return;
      attachViewer(ws, video, signal, pinned, {
        ...options, allowControl, stage, fail, input,
        blocked() {
          if (signal.aborted || visible) return;
          clearTimeout(timer);
          options.blocked();
        },
        inventory(displays, active) {
          if (signal.aborted) return;
          if (active) pinned = active;
          alternatives = !!pinned && !active && displays.length > 0;
          options.inventory?.(displays, active);
        },
      });
    }

    stage('signaling');
    void open().catch(() => fail('closed'));
  }

  start();
}
