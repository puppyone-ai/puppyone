import React, { useState, type HTMLAttributes, type ReactNode } from 'react';
import { ChevronRight, Plus, Users } from 'lucide-react';
import { DisclosureReveal } from '../motion/motionPrimitives';
import { useAdeI18n } from '../i18n';
import { ProviderMark } from '../agentMarks';
import { compactTime } from './sidebarHelpers';
import type { SidebarStatusPriority } from '../types';
import { StatusMark } from './StatusMark';

interface GroupProps {
  name: string;
  count: number;
  searching: boolean;
  children: ReactNode;
  // Saved groups persist folding in the library. Directory groups need only local state.
  disclosure?: { expanded: boolean; toggle: () => void };
  onNewChat?: () => void;
  addLabel?: string;
  editor?: ReactNode;
  status?: ReactNode;
  menu?: ReactNode;
  menuOpen?: boolean;
  guide?: ReactNode;
  headingProps?: Pick<HTMLAttributes<HTMLDivElement>, 'onDrop' | 'onDragOver' | 'onContextMenu'>;
}

export function SessionGroup({
  name, count, searching, children, disclosure, onNewChat, addLabel, editor, status, menu, menuOpen, guide, headingProps,
}: GroupProps) {
  const { t } = useAdeI18n();
  const [folded, setFolded] = useState(false);
  const expanded = searching || (disclosure?.expanded ?? !folded);
  const label = addLabel ?? t('newChat');
  if (searching && !count) return null;
  return <section className="ade-space-group">
    <div className="ade-space-row" data-tree={!!guide || undefined} data-menu-open={menuOpen || undefined} {...headingProps}>
      {guide}
      {editor ?? <button type="button" className="ade-space-header-btn" aria-expanded={expanded}
        onClick={disclosure?.toggle ?? (() => setFolded(value => !value))}>
        <ChevronRight size={15} className="ade-space-chevron" aria-hidden="true" />
        <span className="ade-space-name">{name}</span>
        {count > 0 && <small>{count}</small>}
      </button>}
      {!expanded && status}
      {(onNewChat || menu) && <div className="ade-space-hover-actions">
        {onNewChat && <button type="button" className="ade-row-icon-btn" aria-label={label} title={label}
          onClick={onNewChat}><Plus size={14} /></button>}
        {menu}
      </div>}
    </div>
    <DisclosureReveal open={expanded} suspendAnimation={searching}>
      {children}
    </DisclosureReveal>
  </section>;
}

interface RowProps extends Omit<HTMLAttributes<HTMLDivElement>, 'onSelect'> {
  selected?: boolean;
  onSelect?: () => void;
  onPrepare?: () => void;
  cancelPrepare?: () => void;
}

export function SessionRow({ selected, onSelect, onPrepare, cancelPrepare, children, ...props }: RowProps) {
  return <div {...props} className="ade-card-row" role="button" tabIndex={onSelect ? 0 : -1}
    aria-disabled={!onSelect || undefined} data-selected={selected} aria-pressed={selected}
    onPointerEnter={event => { if (event.pointerType === 'mouse') onPrepare?.(); }}
    onPointerLeave={cancelPrepare} onPointerDown={cancelPrepare} onBlur={cancelPrepare}
    onFocus={event => { if (event.target.matches(':focus-visible')) onPrepare?.(); }}
    onClick={onSelect}
    onKeyDown={event => {
      // A nested rename field or menu button owns its own Enter/Space.
      if (event.target === event.currentTarget && (event.key === 'Enter' || event.key === ' ')) {
        event.preventDefault();
        onSelect?.();
      }
    }}>
    {children}
  </div>;
}

const STATUS_WORDS = {
  running: 'sb.statusRunning',
  waiting: 'sb.statusWaiting',
  failed: 'sb.statusFailed',
} as const;

/**
 * Rust `card_row.rs::render_two_line_card_row`: line 1 is the status lane and
 * the title; line 2 the time, each chat's provider logo, and the status words
 * (only "Needs approval" and "Failed" carry colour).
 */
export function TwoLineBody({
  updatedAt,
  providers,
  status,
  compact,
  dark = false,
  titleSlot,
  isSharedTeam,
  owner,
}: {
  updatedAt?: number;
  providers: (string | undefined)[];
  status?: SidebarStatusPriority | null;
  compact: boolean;
  dark?: boolean;
  titleSlot: React.ReactNode;
  isSharedTeam?: boolean;
  owner?: React.ReactNode;
}) {
  const { t, lang } = useAdeI18n();
  const time = updatedAt ? compactTime(updatedAt, lang, t) : '';
  const words = status && status !== 'unread' ? STATUS_WORDS[status] : null;
  const parts: React.ReactNode[] = [];
  if (time) parts.push(<span key="time" className="ade-two-meta-time">{time}</span>);
  if (providers.length > 0) {
    parts.push(
      <span key="logos" className="ade-two-meta-logos">
        {providers.map((provider, index) => (
          <ProviderMark key={`${provider}-${index}`} id={provider} size={12} />
        ))}
      </span>,
    );
  }
  const tail: React.ReactNode[] = [];
  if (words) {
    tail.push(
      <span key="status" className="ade-two-meta-status" data-kind={status ?? undefined}>
        {t(words)}
      </span>,
    );
  }
  if (isSharedTeam) tail.push(<Users key="team" size={11} strokeWidth={1.7} aria-hidden="true" />);
  return (
    <>
      <span className="ade-two-lead" data-compact={compact ? 'true' : undefined}>
        {status && <StatusMark kind={status} size={compact ? 10 : 16} dark={dark} />}
      </span>
      <span className="ade-two-copy">
        <span className="ade-two-title">
          {titleSlot}
          {owner}
        </span>
        <span className="ade-two-meta">
          {parts}
          {tail.map((node, index) => (
            <React.Fragment key={index}>
              {(parts.length > 0 || index > 0) && <span className="ade-two-meta-sep">·</span>}
              {node}
            </React.Fragment>
          ))}
        </span>
      </span>
    </>
  );
}
