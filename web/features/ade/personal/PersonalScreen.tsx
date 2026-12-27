import { useEffect, useRef, useState } from 'react';
import { ScreenSizeButton } from '../drawer/DrawerHeader';
import { MousePointer2 } from 'lucide-react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import {
  openScreen, type Display, type ScreenControl, type ScreenMode as Mode, type ScreenTarget as Target, type Subscription,
} from '@/client/application/screen/personal';
import { screenFailure, stages } from './screenStatus';
import { PersonalSkeleton } from './PersonalSkeleton';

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

function ControlButton({ mode, control }: {
  mode: Mode; control: React.MutableRefObject<ScreenControl | undefined>;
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


export function PersonalScreen(props: Target) {
  return <ScreenGroup key={JSON.stringify([props.caller.owner, props.caller.clientId, props.registration])} {...props} />;
}

// Every preview gets a separate ticket and peer. Only the primary binds input.
function useScreenDisplay({ caller, registration, allowControl }: Target, display: string, parent?: string) {
  const { t } = useAdeI18n();
  const video = useRef<HTMLVideoElement>(null);
  const pinned = useRef(display);
  const [selected, setSelected] = useState(display);
  const [subscription, setSubscription] = useState<Subscription>();
  const [displays, list] = useState<Display[]>([]);
  const [status, setStatus] = useState<Status>({ label: 'device.connecting' });
  const [attempt, retry] = useState(0);
  const control = useRef<ScreenControl>();
  const [mode, setMode] = useState<Mode>('pending');
  useEffect(() => {
    const controller = new AbortController();
    openScreen({ caller, registration, allowControl }, video.current!, controller.signal, pinned.current, {
      parent,
      stage(key) {
        if (key === 'signaling') setSubscription(undefined);
        setStatus({ label: stages[key] });
      },
      fail: code => setStatus({ label: screenFailure(code), action: 'retry' }),
      blocked: () => setStatus({ label: 'device.screenPlay', action: 'play' }),
      playing: () => setStatus(null),
      control(next, lease) {
        control.current = lease;
        setMode(next);
      },
      opened: setSubscription,
      inventory(options, active) {
        list(options);
        if (active) {
          pinned.current = active;
          setSelected(active);
        }
      },
    });
    return () => controller.abort();
  }, [caller, registration, allowControl, parent, attempt]);

  const stage = (
    <div className="po-server-video-stage" data-mode={status ? 'pending' : mode}>
      <video ref={video} muted playsInline autoPlay tabIndex={-1}
        aria-label={t('dr.screen')} style={{ opacity: status ? 0 : 1 }} />
      {!status && mode === 'ready' && <span className="po-server-control-hint">{t('device.screenControlHint')}</span>}
      {status && <div role="status" className="personal-center">
        {!status.action && <PersonalSkeleton kind="screen" />}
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

function Preview({ target, display, parent, index, choose }: {
  target: Target; display: string; parent: string; index: number; choose: (id: string) => void;
}) {
  const { t } = useAdeI18n();
  const { stage, status } = useScreenDisplay(target, display, parent);
  return <div className="po-server-preview">
    {stage}
    {!status && <button type="button" className="po-server-focus-display"
      aria-label={`${t('device.focusDisplay')} ${index + 1}`}
      onClick={() => choose(display)} />}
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
  const previews = showAll ? group?.previews ?? [] : [];
  return <>
    <div className="ade-drawer-subbar">
      <ControlButton mode={status ? 'pending' : mode} control={control} />
      {(displays.length > 1 || missing) && <select aria-label={t('device.display')}
        value={missing ? '' : selected}
        onChange={event => choose(event.target.value)}>
        {missing && <option disabled value="">{t('device.chooseDisplay')}</option>}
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
      {group && previews.map(id => <Preview key={group.id + ':' + id}
        target={target} display={id} parent={group.id} choose={choose} index={displays.findIndex(d => d.id === id)} />)}
    </div>
  </>;
}
