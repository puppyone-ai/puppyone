'use client';

import { useSidebarComputers } from '../store/sidebarComputers';

/**
 * The web sidebar's own chrome. A browser tab has no title bar and no traffic
 * lights, so the sidebar's 48px band carries the product mark and the
 * hide control, and a hidden sidebar leaves a rail of the same computer tiles
 * behind instead of vanishing: computers stay one click away and the mark
 * stays where it was, turning into the show control on hover.
 */
import React, { useCallback, useState } from 'react';
import { PanelLeft, SquarePen } from 'lucide-react';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { useComputerTarget } from '../computer/useComputerTarget';
import { ComputerTiles } from './SidebarLayouts';
import { SidebarAccountFooter } from './SidebarMenus';

const PRODUCT_NAME = 'PuppyOne';

/**
 * The puppy mark. The stylesheet picks the drawing for the theme (`.dark`),
 * so the server-rendered band never disagrees with the client's theme.
 */
export function PuppyOneMark() {
  return <span className="ade-brand-mark" aria-hidden="true" />;
}

/** "⌥N" on a Mac, "Alt+N" elsewhere (the browser keeps ⌘T for itself). */
export function newChatShortcut(): string {
  if (typeof navigator === 'undefined') return 'Alt+N';
  return /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent) ? '⌥N' : 'Alt+N';
}

/** New chat following L07: active/open chat computer, picker in pure Home grid, or create when empty. */
export function useNewChat(): () => void {
  const { openNewChat } = useAdeRuntime();
  const target = useComputerTarget();
  return useCallback(() => {
    if (target) target.newChat?.();
    else openNewChat();
  }, [target, openNewChat]);
}

export function SidebarTopBar({ onCollapse }: { onCollapse: () => void }) {
  const { t } = useAdeI18n();
  return (
    <div className="ade-sidebar-top">
      <span className="ade-sidebar-brand">
        <PuppyOneMark />
        <span className="ade-sidebar-brand-name">{PRODUCT_NAME}</span>
      </span>
      <button
        type="button"
        className="ade-chrome-toggle-btn"
        aria-label={t('sb.hide')}
        title={t('sb.hideShortcut')}
        onClick={onCollapse}
      >
        <PanelLeft size={15} strokeWidth={1.7} />
      </button>
    </div>
  );
}

/** The hidden sidebar: mark (show control on hover), ✎, computer tiles, account. */
export function CollapsedSidebarRail({ onExpand }: { onExpand?: () => void } = {}) {
  const { t } = useAdeI18n();
  const machineRows = useSidebarComputers();
  const { library } = useAdeRuntime();
  const newChat = useNewChat();
  const target = useComputerTarget();
  const [accountMenuOpen, setAccountMenuOpen] = useState(false);

  return (
    <aside className="ade-sidebar ade-collapsed-rail" aria-label={t('sb.collapsedLabel')}>
      <div className="ade-collapsed-rail-top">
        <button
          type="button"
          className="ade-collapsed-rail-logo"
          aria-label={t('shell.showSidebar')}
          title={t('sb.showShortcut')}
          onClick={onExpand ?? (() => library.setSidebarCollapsed(false))}
        >
          <PuppyOneMark />
          <span className="ade-collapsed-rail-logo-hover" aria-hidden="true">
            <PanelLeft size={15} strokeWidth={1.7} />
          </span>
        </button>
      </div>

      {machineRows.some(row => row.kind !== 'creation') && (
        <>
          <button
            type="button"
            className="ade-chrome-toggle-btn ade-collapsed-rail-new"
            disabled={!!target && !target.newChat}
            aria-label={t('newChat')}
            title={`${t('newChat')} (${newChatShortcut()})`}
            onClick={newChat}
          >
            <SquarePen size={15} strokeWidth={1.7} />
          </button>
          <div className="ade-collapsed-rail-rule" aria-hidden="true" />
        </>
      )}

      <div
        className="ade-collapsed-rail-tiles"
        role="tablist"
        aria-orientation="vertical"
        aria-label={t('sb.computers')}
      >
        <ComputerTiles kind="grid" />
      </div>

      <SidebarAccountFooter
        compact
        accountMenuOpen={accountMenuOpen}
        onToggleMenu={() => setAccountMenuOpen(open => !open)}
        onCloseMenu={() => setAccountMenuOpen(false)}
      />
    </aside>
  );
}
