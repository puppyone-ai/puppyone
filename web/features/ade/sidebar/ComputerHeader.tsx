'use client';

import { MoreHorizontal, Search, SquarePen } from 'lucide-react';
import { useAdeI18n } from '../i18n';
import { menuTriggerProps } from '../menu/AdeMenu';
import type { PersonalHost } from '../store/personalHosts';
import type { ComputerMenuTarget, ContextMenuState } from './sidebarHelpers';

const systemIcons = { darwin: 'os-apple', win32: 'os-win', linux: 'os-linux' };

interface HeaderProps {
  name: string;
  platform?: PersonalHost['platform'];
  offline?: boolean;
  onInspect?: () => void;
  onNewChat?: () => void;
  onSearch?: () => void;
  more?: {
    target: ComputerMenuTarget;
    open: ContextMenuState;
    onToggle: (menu: ContextMenuState) => void;
  };
}

/** Selected computer row shared by the grid and rail, including personal hosts. */
export function ComputerHeader({ name, platform, offline, onInspect, onNewChat, onSearch, more }: HeaderProps) {
  const { t } = useAdeI18n();
  const title = <>
    {platform && <span className="ade-computer-system" aria-hidden="true"
      style={{ maskImage: `url(/icons/${systemIcons[platform]}.svg)` }} />}
    <strong title={name}>{name}</strong>
  </>;
  return <div className="ade-chosen-header" data-offline={offline || undefined}>
    <div className="ade-chosen-header-lead">
      {onInspect
        ? <button type="button" className="ade-chosen-header-name" onClick={onInspect}>{title}</button>
        : <div className="ade-chosen-header-name">{title}</div>}
      {more && <button {...menuTriggerProps} type="button" className="ade-row-icon-btn"
        aria-label={t('sb.more')} aria-haspopup="menu" aria-expanded={isCurrentMenu(more)}
        onClick={event => {
          event.stopPropagation();
          const { left, bottom } = event.currentTarget.getBoundingClientRect();
          more.onToggle({ ...more.target, x: left, y: bottom + 4 });
        }}>
        <MoreHorizontal size={13} strokeWidth={1.9} />
      </button>}
    </div>
    <div className="ade-chosen-header-trail">
      {onSearch && <button type="button" className="ade-row-icon-btn"
        aria-label={t('sb.search')} onClick={onSearch}>
        <Search size={14} strokeWidth={1.8} />
      </button>}
      <button type="button" className="ade-row-icon-btn" aria-label={t('newChat')} title={t('newChat')}
        disabled={!onNewChat} onClick={onNewChat}>
        <SquarePen size={15} strokeWidth={1.8} />
      </button>
    </div>
  </div>;
}

function isCurrentMenu({ target, open }: NonNullable<HeaderProps['more']>) {
  return target.kind === 'machine'
    ? open?.kind === 'machine' && open.projectId === target.projectId
    : open?.kind === 'host' && open.registrationId === target.registrationId;
}
