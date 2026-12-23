import { useEffect, useRef, useState } from 'react';
import { Maximize2, Minimize2 } from 'lucide-react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { type Caller, hostSocket } from './identity';
import { type Display, screenFailure, stages, viewer } from './screenViewer';
import { HostSkeleton } from './HostSkeleton';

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
    document.addEventListener('keydown', escape, true);
    return () => {
      document.removeEventListener('fullscreenchange', changed);
      document.removeEventListener('keydown', escape, true);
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

export function PersonalScreen({ caller, registration }: { caller: Caller; registration: string }) {
  const { t } = useAdeI18n();
  const video = useRef<HTMLVideoElement>(null);
  const { surface, full, toggle } = useScreenSize();
  const [display, choose] = useState('');
  const [displays, list] = useState<Display[]>([]);
  const [status, setStatus] = useState<Status>({ label: 'device.connecting' });
  const [attempt, retry] = useState(0);
  useEffect(() => {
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
    const fail = (code: string) => stop(screenFailure(code));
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
      visible = true;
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
      const accept = viewer(ws, element, signal, display, { stage, fail, blocked });
      ws.onclose = () => fail('closed');
      let queue = Promise.resolve();
      ws.onmessage = event => {
        queue = queue.then(async () => {
          const options = await accept(JSON.parse(event.data));
          if (!signal.aborted && options) list(options);
        }).catch(error => fail(error.message));
      };
    }).catch(() => fail('closed'));
    return () => controller.abort();
  }, [caller, registration, display, attempt]);

  return <div className="personal-video" ref={surface}>
    <div className="ade-drawer-subbar">
      <small>{t('device.viewOnly')}</small>
      {displays.length > 1 && <select aria-label={t('device.display')}
        value={displays.find(item => item.id === display)?.id || displays[0].id}
        onChange={event => choose(event.target.value)}>
        {displays.map(({ id }, index) => <option key={id} value={id}>{t('device.display')} {index + 1}</option>)}
      </select>}
      {(document.fullscreenEnabled || 'showPopover' in HTMLElement.prototype) && <button className="ade-subbar-icon-btn"
        aria-label={t(full ? 'device.screenExit' : 'device.screenFull')}
        onClick={() => void toggle()}>
        {full ? <Minimize2 size={15} /> : <Maximize2 size={15} />}
      </button>}
    </div>
    <div className="po-host-video-stage">
      <video ref={video} muted playsInline autoPlay style={{ opacity: status ? 0 : 1 }} />
      {status && <div role="status" className="personal-center">
        {!status.action && <HostSkeleton kind="screen" />}
        {status.action !== 'play' && t(status.label)}
        {status.action && <button className="ade-inline-link" onClick={() => {
          if (status.action === 'play') void video.current?.play().catch(() => retry(n => n + 1));
          else retry(n => n + 1);
        }}>{t(status.action === 'play' ? 'device.screenPlay' : 'device.again')}</button>}
      </div>}
    </div>
  </div>;
}
