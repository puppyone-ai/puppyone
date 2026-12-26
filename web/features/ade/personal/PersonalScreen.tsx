import { useEffect, useRef, useState } from 'react';
import { ScreenSizeButton } from '../drawer/DrawerHeader';
import { MousePointer2 } from 'lucide-react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { type Caller, hostSocket } from './identity';
import { type Display, type Subscription, screenFailure, stages, viewer } from './screenViewer';
import { HostSkeleton } from './HostSkeleton';
import { bindScreenControl } from './screenControl';

type Status = { label: AdeMessageKey; action?: 'play' | 'retry' } | null;

// Embedded browsers may advertise the Fullscreen API but reject its use.
// Keep the same video element and peer when expanding inside the window.
function useScreenSize() {
  const surface = useRef<HTMLDivElement>(null);
  const [full, expand] = useState(false);
  useEffect(() => {
    const element = surface.current!;
    const changed = () => expand(document.fullscreenElement === element);
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && element.hasAttribute('popover')) {
        event.preventDefault();
        event.stopPropagation();
        element.removeAttribute('popover');
        expand(false);
      }
    };
    document.addEventListener('fullscreenchange', changed);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('fullscreenchange', changed);
      document.removeEventListener('keydown', escape);
    };
  }, []);
  const toggle = async () => {
    const element = surface.current;
    if (!element) return;
    if (document.fullscreenElement === element) return document.exitFullscreen();
    if (element.hasAttribute('popover')) {
      element.removeAttribute('popover');
      expand(false);
      return;
    }
    if (document.fullscreenEnabled) {
      try { await element.requestFullscreen(); return; }
      catch { /* Fall back to the browser's top layer below. */ }
    }
    if (element.isConnected && element.showPopover) {
      element.setAttribute('popover', 'manual');
      try { element.showPopover(); expand(true); }
      catch { element.removeAttribute('popover'); }
    }
  };
  return { surface, full, toggle };
}

type Mode = 'pending' | 'view' | 'ready' | 'active';

function ControlButton({ mode, control }: {
  mode: Mode; control: React.MutableRefObject<ReturnType<typeof bindScreenControl> | undefined>;
}) {
  const { t } = useAdeI18n();
  if (mode === 'pending') return <span />;
  if (mode === 'view') return <small title={t('device.screenControlOff')}>{t('device.viewOnly')}</small>;
  const active = mode === 'active';
  const label = t(active ? 'dr.releaseControl' : 'dr.takeControl');
  return <button type="button" className={active ? 'ade-screen-tb-btn ade-screen-tb-btn-active' : 'ade-screen-tb-btn'}
    aria-label={label}
    onMouseDown={event => event.preventDefault()}
    onClick={() => active ? control.current?.release() : control.current?.take()}>
    <MousePointer2 size={13} strokeWidth={1.8} />
    {label}
    {active && <kbd className="ade-screen-esc-hint">esc</kbd>}
  </button>;
}

type Target = { caller: Caller; registration: string };

export function PersonalScreen(props: Target) {
  return <ScreenGroup key={JSON.stringify([props.caller.owner, props.caller.clientId, props.registration])} {...props} />;
}

// Every preview gets a separate ticket and peer. Only the primary binds input.
function useScreenDisplay({ caller, registration }: Target, display: string, parent?: string) {
  const { t } = useAdeI18n();
  const video = useRef<HTMLVideoElement>(null);
  const pinned = useRef(display);
  const [selected, setSelected] = useState(display);
  const [subscription, setSubscription] = useState<Subscription>();
  const [displays, list] = useState<Display[]>([]);
  const [status, setStatus] = useState<Status>({ label: 'device.connecting' });
  const busyRetries = useRef(0);
  const [attempt, retry] = useState(0);
  const control = useRef<ReturnType<typeof bindScreenControl>>();
  const [mode, setMode] = useState<Mode>('pending');
  useEffect(() => {
    setSubscription(undefined);
    const controller = new AbortController();
    const { signal } = controller;
    const element = video.current!;
    let timer: ReturnType<typeof setTimeout>;
    let frame = 0;
    let visible = false;
    const stop = (label: AdeMessageKey) => {
      if (signal.aborted) return;
      setStatus({ label, action: 'retry' });
      controller.abort();
    };
    let reconnect: ReturnType<typeof setTimeout> | undefined;
    const fail = (code: string) => {
      if (signal.aborted) return;
      // A display switch can reach the Host before the prior capture has closed.
      if (code === 'busy' && pinned.current && !visible && busyRetries.current < 2) {
        controller.abort();
        setStatus({ label: 'device.connecting' });
        reconnect = setTimeout(() => retry(n => n + 1), 450 * ++busyRetries.current);
        return;
      }
      stop(screenFailure(code));
    };
    let channel: RTCDataChannel | null | undefined;
    const input = (next: typeof channel) => {
      if (next === channel && control.current) return;
      control.current?.dispose();
      control.current = undefined;
      channel = next;
      if (signal.aborted) return;
      if (!visible || !next) {
        setMode(next === null ? 'view' : 'pending');
        return;
      }
      control.current = bindScreenControl(element, next, enabled => setMode(enabled ? 'active' : 'ready'),
        () => fail('closed'));
      setMode('ready');
    };
    setMode('pending');
    const stage = (key: keyof typeof stages) => {
      if (signal.aborted || visible) return;
      clearTimeout(timer);
      const { label, error, wait } = stages[key];
      setStatus({ label });
      timer = setTimeout(() => stop(error), wait);
    };
    const playing = () => {
      if (signal.aborted || !element.videoWidth) return;
      clearTimeout(timer);
      busyRetries.current = 0;
      visible = true;
      input(channel);
      setStatus(null);
    };
    const blocked = () => {
      clearTimeout(timer);
      setStatus({ label: 'device.screenPlay', action: 'play' });
    };
    // Keep the element rendered while negotiating. A hidden autoplay video
    // can stall in a background tab. Reveal only after a decoded frame.
    if (element.requestVideoFrameCallback) frame = element.requestVideoFrameCallback(playing);
    else element.onplaying = playing;
    signal.addEventListener('abort', () => {
      clearTimeout(timer);
      if (frame) element.cancelVideoFrameCallback(frame);
      element.onplaying = null;
    }, { once: true });
    stage('signaling');
    void hostSocket(caller, 'screen', registration, signal).then(ws => {
      if (signal.aborted) return;
      const accept = viewer(ws, element, signal, pinned.current, {
        stage, fail, blocked, input, parent, opened: setSubscription,
        inventory(options, active) {
          list(options);
          if (active) {
            pinned.current = active;
            setSelected(active);
          }
        },
      });
      ws.onclose = () => fail('closed');
      let queue = Promise.resolve();
      ws.onmessage = event => {
        queue = queue.then(async () => {
          await accept(JSON.parse(event.data));
        }).catch(error => fail(error.message));
      };
    }).catch(() => fail('closed'));
    return () => {
      clearTimeout(reconnect);
      controller.abort();
    };
  }, [caller, registration, parent, attempt]);

  const stage = (
    <div className="po-server-video-stage" data-mode={status ? 'pending' : mode}>
      <video ref={video} muted playsInline autoPlay tabIndex={-1}
        aria-label={t('dr.screen')} style={{ opacity: status ? 0 : 1 }} />
      {!status && mode === 'ready' && <span className="po-server-control-hint">{t('device.screenControlHint')}</span>}
      {status && <div role="status" className="personal-center">
        {!status.action && <HostSkeleton kind="screen" />}
        {status.action !== 'play' && t(status.label)}
        {status.action && <button className="ade-inline-link" onClick={() => {
          if (status.action === 'play') void video.current?.play().catch(() => retry(n => n + 1));
          else retry(n => n + 1);
        }}>{t(status.action === 'play' ? 'device.screenPlay' : 'device.again')}</button>}
      </div>}
    </div>
  );
  return { stage, displays, selected, subscription, status, mode, control };
}

function Preview({ target, display, parent, index }: {
  target: Target; display: string; parent: string; index: number;
}) {
  const { t } = useAdeI18n();
  const { stage } = useScreenDisplay(target, display, parent);
  return <div className="po-server-preview">
    {stage}
    <small>{t('device.display')} {index + 1} · {t('device.viewOnly')}</small>
  </div>;
}

function ScreenGroup(target: Target) {
  const [display, choose] = useState('');
  const [showAll, setShowAll] = useState(false);
  // Keep the fullscreen element mounted when replacing all peers.
  const { surface, full, toggle } = useScreenSize();
  return <div className="personal-video" ref={surface}>
    <ScreenLayout key={display} target={target} {...{ display, choose, showAll, setShowAll, full, toggle }} />
  </div>;
}

function ScreenLayout({ target, display, choose, showAll, setShowAll, full, toggle }: {
  full: boolean; toggle: () => Promise<void>;
  target: Target; display: string; choose: (id: string) => void;
  showAll: boolean; setShowAll: React.Dispatch<React.SetStateAction<boolean>>;
}) {
  const { t } = useAdeI18n();
  const { stage, displays, selected, subscription, status, mode, control } = useScreenDisplay(target, display);
  const missing = !!selected && displays.length > 0 && !displays.some(d => d.id === selected);
  const group = !status && subscription?.display === selected ? subscription : undefined;
  const previews = group && showAll
    ? displays.filter(d => d.id !== selected).slice(0, group.limit - 1) : [];
  return <>
    <div className="ade-drawer-subbar">
      <ControlButton mode={status ? 'pending' : mode} control={control} />
      {(displays.length > 1 || missing) && <select aria-label={t('device.display')}
        value={missing ? '' : selected}
        onChange={event => choose(event.target.value)}>
        {missing && <option disabled value="">{t('device.noDisplay')}</option>}
        {displays.map(({ id }, index) => <option key={id} value={id}>{t('device.display')} {index + 1}</option>)}
      </select>}
      {group && <button type="button" className="ade-screen-tb-btn"
        aria-pressed={showAll} onClick={() => setShowAll(value => !value)}>
        {t(showAll ? 'device.singleDisplay' : 'device.allDisplays')}
      </button>}
      {(document.fullscreenEnabled || 'showPopover' in HTMLElement.prototype) &&
        <ScreenSizeButton personal expanded={full} ready={!status} onToggle={() => void toggle()}
          label={t(full ? 'device.screenExit' : 'device.screenFull')} />}
    </div>
    <div className="po-server-displays" data-count={1 + previews.length}>
      {stage}
      {group && previews.map(item => <Preview key={group.id + ':' + item.id}
        target={target} display={item.id} parent={group.id} index={displays.indexOf(item)} />)}
    </div>
  </>;
}
