'use client';

import { usePersonal } from '../personal/navigation';
import { useAdeI18n } from '../i18n';
import { HOME_SCREEN_ASPECT } from '../home/homeLayout';
import { useAdeRuntime } from '../store/adeRuntime';
import type { PersonalComputerRow } from '@/client/application/computers';
import { ComputerTab } from './ComputerTab';
import type { ContextMenuState } from '../sidebar/sidebarHelpers';
import { ComputerMark } from './ComputerMark';

const platforms = { '': '', darwin: 'macOS', win32: 'Windows', linux: 'Linux' };
// Keep in sync with Desktop's peer_identity, including the offline notice.
const shapes = { '': 'thinkpad', darwin: 'macbook', win32: 'thinkpad', linux: 'imacg4' } as const;
const colors = { '': 0x5f6670, darwin: 0x5f6670, win32: 0x5d7d9c, linux: 0x9c7c57 };

export function PersonalComputerMark({ computer, size = 18, inkOverride }: {
  computer: PersonalComputerRow; size?: number; inkOverride?: string;
}) {
  const { dark } = useAdeRuntime();
  return <ComputerMark shape={shapes[computer.platform]} color={colors[computer.platform]} dark={dark}
    size={size} inkOverride={inkOverride} />;
}

export function DirectoryRetry() {
  const { t } = useAdeI18n();
  const { personalComputersFailed, refreshMachines } = useAdeRuntime();
  return personalComputersFailed ? (
    <button type="button" className="ade-device-retry" onClick={() => void refreshMachines()}>
      {t('device.retry')}
    </button>
  ) : null;
}

type Props = { computer: PersonalComputerRow; onOpenMenu?: (menu: ContextMenuState) => void } & (
  | { view: 'home' | 'mini'; width: number }
  | { view: 'grid' | 'rail' | 'row' | 'place' }
);

export function PersonalComputer(props: Props) {
  const { computer, view } = props;
  const { t } = useAdeI18n();
  const { open, active } = usePersonal();
  const platform = platforms[computer.platform];
  const status = t(`device.${computer.status}`);
  const label = [computer.name, t('device.personal'), platform, status].filter(Boolean).join(' · ');
  const mark = (size: number) => <PersonalComputerMark computer={computer} size={size} />;
  const badge = <span className="ade-device-status" data-status={computer.status}>{status}</span>;
  const trigger = {
    title: label, 'aria-label': label,
    onClick: () => open(computer),
  };
  if (view === 'place') {
    return (
      <button type="button" role="menuitem" {...trigger} className="ade-place-menu-row">
        {mark(16)}<span className="ade-place-menu-name">{computer.name}</span>{badge}
      </button>
    );
  }
  if (view === 'home' || view === 'mini') {
    return (
      <button type="button" {...trigger} style={{ width: props.width }}
        className={view === 'home' ? 'ade-home-card ade-device-card' : 'ade-home-mini-tile ade-device-card'}>
        <span className="ade-device-screen" style={{ height: Math.round(props.width / HOME_SCREEN_ASPECT) }}>
          {mark(Math.min(64, Math.round(props.width * 0.26)))}
          {view === 'home' && <span>{t('device.personal')} · {platform}</span>}
        </span>
        <span className="ade-home-card-caption">
          <span className="ade-home-card-name">{computer.name}</span>
          {view === 'home' && badge}
        </span>
      </button>
    );
  }
  if (view === 'row') {
    return (
      <button type="button" className="ade-device-row" {...trigger}>
        {mark(17)}<span className="ade-home-card-name">{computer.name}</span>{badge}
      </button>
    );
  }
  return <ComputerTab kind={view} label={label} onSelect={trigger.onClick} mark={mark(18)}
    selected={active?.computer.registrationId === computer.registrationId} offline={computer.status === 'offline'}
    menu={{ kind: 'computer', registrationId: computer.registrationId }} onOpenMenu={props.onOpenMenu} />;
}
