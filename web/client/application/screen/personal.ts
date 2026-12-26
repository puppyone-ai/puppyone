import { loadClient, loadedClient } from '../../bindings/runtime';
import { openServerRelay } from '../personal/admission';
import { currentLogin } from '../login';
import { type Caller } from '../../cloud_access/computerIdentity';
import { viewer, type Callbacks } from '../../server_access/screen/personal';
import { bindScreenControl } from '../../server_access/screen/input';

export type { Display, Subscription } from '../../server_access/screen/personal';
export type { Caller };
export type ScreenControl = ReturnType<typeof bindScreenControl>;
export type ScreenTarget = { caller: Caller; registration: string; allowControl?: boolean };
export type ScreenInput = (changed: (enabled: boolean) => void) => ScreenControl;
type Options = Omit<Callbacks, 'input' | 'allowControl'> & {
  input: (activate: ScreenInput | null | undefined) => void;
};

export function displayRetryDelay(pinned: string, attempt: number): number {
  return loadedClient()?.display_retry_delay_ms(!!pinned, attempt) ?? 0;
}

export function openScreen(
  target: ScreenTarget, element: HTMLVideoElement, cancelled: AbortSignal, display: string, options: Options,
) {
  const signal = AbortSignal.any([cancelled, currentLogin()]);
  const { caller, registration, allowControl } = target;
  const { fail, input } = options;
  async function open() {
    if (!loadedClient()) await loadClient();
    signal.throwIfAborted();
    const ws = await openServerRelay(caller, 'screen', registration, signal);
    if (signal.aborted) return;
    let channel: RTCDataChannel | undefined;
    let activate: ScreenInput | undefined;
    const accept = viewer(ws, element, signal, display, {
      ...options, allowControl,
      input(next) {
        if (next && channel !== next) {
          const lease = next;
          activate = changed => {
            if (signal.aborted || channel !== lease) throw new Error('closed');
            return bindScreenControl(element, lease, changed, () => fail('closed'));
          };
        }
        channel = next ?? undefined;
        if (!next) activate = undefined;
        input(next ? activate : next);
      },
    });
    ws.onclose = () => { if (!signal.aborted) fail('closed'); };
    let queue = Promise.resolve();
    ws.onmessage = event => {
      queue = queue.then(async () => {
        if (!signal.aborted) await accept(JSON.parse(event.data));
      }).catch(error => { if (!signal.aborted) fail(error.message); });
    };
  }
  void open().catch(() => { if (!signal.aborted) fail('closed'); });
}
