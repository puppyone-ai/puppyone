'use client';

import { useId, useRef } from 'react';
import { Folder, X } from 'lucide-react';
import { desktopSchemeForHost } from '@/features/chat-apps/desktop-link';
import { useAdeI18n } from '../i18n';
import { HOME_SCREEN_ASPECT } from '../home/homeLayout';
import { useAdeRuntime } from '../store/adeRuntime';
import type { PersonalHost } from '../store/personalHosts';
import { ComputerMark } from './ComputerMark';

const platforms = { darwin: 'macOS', win32: 'Windows', linux: 'Linux' };
const shapes = { darwin: 'macbook', win32: 'thinkpad', linux: 'nextcube' } as const;

export function DirectoryRetry() {
  const { t } = useAdeI18n();
  const { personalHostsFailed, refreshMachines } = useAdeRuntime();
  return personalHostsFailed ? (
    <button type="button" className="ade-device-retry" onClick={() => void refreshMachines()}>
      {t('device.retry')}
    </button>
  ) : null;
}

type Props = { host: PersonalHost } & (
  | { view: 'home' | 'mini'; width: number }
  | { view: 'grid' | 'rail' | 'row' | 'place' }
);

export function PersonalComputer(props: Props) {
  const { host, view } = props;
  const { dark } = useAdeRuntime();
  const { t } = useAdeI18n();
  const dialog = useRef<HTMLDialogElement>(null);
  const nameId = useId();
  const platform = platforms[host.platform];
  const status = t(`device.${host.status}`);
  const label = [host.name, t('device.personal'), platform, status].join(' · ');
  const mark = (size: number) => (
    <ComputerMark shape={shapes[host.platform]} color={1} dark={dark} size={size} />
  );
  const badge = <span className="ade-device-status" data-status={host.status}>{status}</span>;
  const trigger = {
    title: label, 'aria-label': label, 'aria-haspopup': 'dialog' as const,
    onClick: () => dialog.current?.showModal(),
  };
  if (view === 'place') {
    // The project-only composer cannot start sessions on a personal Host.
    return (
      <button type="button" role="menuitem" disabled className="ade-place-menu-row" title={t('device.handoff')}>
        {mark(16)}<span className="ade-place-menu-name">{host.name}</span>{badge}
      </button>
    );
  }
  return (
    <>
      {view === 'home' || view === 'mini' ? (
        <button type="button" {...trigger} style={{ width: props.width }}
          className={view === 'home' ? 'ade-home-card ade-device-card' : 'ade-home-mini-tile ade-device-card'}>
          <span className="ade-device-screen" style={{ height: Math.round(props.width / HOME_SCREEN_ASPECT) }}>
            {mark(Math.min(64, Math.round(props.width * 0.26)))}
            {view === 'home' && <span>{t('device.personal')} · {platform}</span>}
          </span>
          <span className="ade-home-card-caption">
            <span className="ade-home-card-name">{host.name}</span>
            {view === 'home' && badge}
          </span>
        </button>
      ) : view === 'row' ? (
        <button type="button" className="ade-device-row" {...trigger}>
          {mark(17)}<span className="ade-home-card-name">{host.name}</span>{badge}
        </button>
      ) : (
        <button type="button" className="ade-computer-tile" data-kind={view} data-selected="false" {...trigger}>
          <span className="ade-computer-tile-mark">{mark(18)}</span>
        </button>
      )}
      <dialog ref={dialog} aria-labelledby={nameId} className="ade-device-dialog"
        onClick={event => { if (event.target === event.currentTarget) dialog.current?.close(); }}>
        <div>
          <header>
            {mark(26)}
            <strong id={nameId}>{host.name}</strong>
            <button type="button" aria-label={t('device.close')} onClick={() => dialog.current?.close()}><X size={16} /></button>
          </header>
          <p>{t('device.personal')} · {platform} · {badge}</p>
          <strong>{t('device.folders')}</strong>
          {host.folders.length === 0 ? <p>{t('device.empty')}</p> : (
            <ul>{host.folders.map(folder => (
              <li key={folder.id}>
                <Folder size={16} /><span>{folder.name}</span>
                <small>{t(folder.writable ? 'device.write' : 'device.read')}
                  {folder.terminal && ' · ' + t('device.terminal')}</small>
              </li>
            ))}</ul>
          )}
          <p>{t('device.handoff')}</p>
          <button type="button" className="ade-device-open"
            onClick={() => window.location.assign(`${desktopSchemeForHost(window.location.hostname)}://open`)}>
            {t('device.open')}
          </button>
        </div>
      </dialog>
    </>
  );
}
