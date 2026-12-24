import type { ReactNode } from 'react';
import type { ComputerMenuTarget, ContextMenuState } from '../sidebar/sidebarHelpers';

interface TabProps {
  kind: 'grid' | 'rail';
  label: string;
  hint?: string;
  selected: boolean;
  offline?: boolean;
  chatOwner?: boolean;
  screenFocused?: boolean;
  onSelect: () => void;
  menu: ComputerMenuTarget;
  onOpenMenu?: (menu: ContextMenuState) => void;
  mark: ReactNode;
  led?: 'waiting' | 'failed' | 'running' | 'connecting' | null;
}

export function ComputerTab({ kind, selected, label, hint, offline, chatOwner, screenFocused,
  onSelect, onOpenMenu, menu, mark, led }: TabProps) {
  return <button type="button" role="tab" aria-selected={selected} aria-label={label} title={hint || label}
    className="ade-computer-tile" data-kind={kind} data-selected={selected} data-offline={offline || undefined}
    data-chat-owner={!!chatOwner} data-screen-focused={!!screenFocused} onClick={onSelect}
    onContextMenu={onOpenMenu && (event => {
      event.preventDefault();
      onOpenMenu({ ...menu, x: event.clientX, y: event.clientY });
    })}>
    <span className="ade-computer-tile-mark">{mark}</span>
    {led && <span className="ade-tile-led" data-led={led} aria-hidden="true">
      <span className="ade-tile-led-lamp"><span className="ade-tile-led-core" /></span>
    </span>}
  </button>;
}
