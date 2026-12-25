'use client';

import React, { createContext, useContext, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, LayoutGrid, List, ListTree, Maximize2, Minimize2, MoreHorizontal, Search } from 'lucide-react';
import { useAdeI18n } from '../i18n';
import { updateWorkspacePreferences, useWorkspacePreferences, type AdeFilesViewMode } from '@/lib/workspacePreferences';
import { AdeMenu, useAdeMenuDismiss } from '../menu/AdeMenu';

/** Keep the contextual action with its surface's state and file client. */
export const DrawerActionTarget = createContext<HTMLDivElement | null>(null);

export function DrawerAction({ children }: { children: React.ReactNode }) {
  const target = useContext(DrawerActionTarget);
  return target ? createPortal(children, target) : null;
}

export function DrawerSearchButton({ active, onClick }: { active: boolean; onClick: () => void }) {
  const { t } = useAdeI18n();
  return <button type="button" className="ade-subbar-icon-btn" aria-pressed={active}
    aria-label={t('dr.searchFiles')} title={t('dr.searchFiles')} onClick={onClick}>
    <Search size={15} strokeWidth={1.5} />
  </button>;
}

export function ScreenSizeButton({ expanded, ready, onToggle, label, personal = false }: {
  expanded: boolean; ready: boolean; onToggle: () => void; label: string; personal?: boolean;
}) {
  const inHeader = useContext(DrawerActionTarget) !== null && !expanded;
  if (inHeader && !ready) return null;
  const Icon = expanded ? Minimize2 : Maximize2;
  const compact = inHeader || personal;
  const button = <button type="button" className={compact ? 'ade-subbar-icon-btn' : 'ade-screen-icon-btn'}
    aria-label={label} title={label} disabled={!ready && !expanded} onClick={onToggle}>
    <Icon size={compact ? 15 : 13.5} strokeWidth={compact ? 1.5 : 1.8} />
  </button>;
  return inHeader ? <DrawerAction>{button}</DrawerAction> : button;
}

export function DrawerToggle({ label, hint, live, onClick, children }: {
  label: string; hint: string; live?: boolean; onClick: () => void; children: React.ReactNode;
}) {
  const [hovered, setHovered] = useState(false);
  return <button type="button" className="ade-drawer-expand-chip ade-chrome-trigger-enter"
    title={hint} aria-label={label} data-hovered={hovered}
    onMouseEnter={() => setHovered(true)} onMouseLeave={() => setHovered(false)}
    onClick={() => { setHovered(false); onClick(); }}>
    <span className="ade-expand-chip-layer" data-visible={!hovered}>{children}</span>
    <span className="ade-expand-chip-layer" data-visible={hovered}><DrawerExpandIcon /></span>
    {live && <span className="ade-expand-corner-dot" data-hidden={hovered} />}
  </button>;
}

const DrawerActionRef = createContext<React.Ref<HTMLDivElement>>(null);

export function DrawerFrame({ label, offline, header, children }: {
  label: string; offline?: boolean; header: React.ReactNode; children: React.ReactNode;
}) {
  const [target, setTarget] = useState<HTMLDivElement | null>(null);
  return <aside className="ade-drawer" aria-label={label} data-offline={offline || undefined}>
    <DrawerActionRef.Provider value={setTarget}>{header}</DrawerActionRef.Provider>
    <DrawerActionTarget.Provider value={target}>
      <div className="ade-drawer-body">{children}</div>
    </DrawerActionTarget.Provider>
  </aside>;
}

function DrawerFileOptions({ filesView, onSelectView }: {
  filesView: AdeFilesViewMode;
  onSelectView: (mode: AdeFilesViewMode) => void;
}) {
  const { t } = useAdeI18n();
  const { adeShowHiddenFiles } = useWorkspacePreferences();
  return <>
    <button
      type="button"
      role="menuitemradio"
      aria-checked={filesView === 'icons'}
      className="ade-menu-item"
      onClick={() => onSelectView('icons')}
    >
      <LayoutGrid size={14} strokeWidth={1.7} />
      <span className="ade-menu-item-label">{t('dr.icons')}</span>
      {filesView === 'icons' && <Check size={13} strokeWidth={2} />}
    </button>
    <button
      type="button"
      role="menuitemradio"
      aria-checked={filesView === 'list'}
      className="ade-menu-item"
      onClick={() => onSelectView('list')}
    >
      <List size={14} strokeWidth={1.7} />
      <span className="ade-menu-item-label">{t('dr.list')}</span>
      {filesView === 'list' && <Check size={13} strokeWidth={2} />}
    </button>
    <button
      type="button"
      role="menuitemradio"
      aria-checked={filesView === 'outline'}
      className="ade-menu-item"
      onClick={() => onSelectView('outline')}
    >
      <ListTree size={14} strokeWidth={1.7} />
      <span className="ade-menu-item-label">{t('dr.outline')}</span>
      {filesView === 'outline' && <Check size={13} strokeWidth={2} />}
    </button>
    <button
      type="button"
      role="menuitemcheckbox"
      aria-checked={adeShowHiddenFiles}
      className="ade-menu-item"
      onClick={() => updateWorkspacePreferences({ adeShowHiddenFiles: !adeShowHiddenFiles })}
    >
      <span className="ade-menu-item-label">{t('dr.showHidden')}</span>
      {adeShowHiddenFiles && <Check size={13} strokeWidth={2} />}
    </button>
    <div className="ade-menu-divider" />
  </>;
}

interface DrawerHeaderProps {
  fileMenu?: { view: AdeFilesViewMode; select: (mode: AdeFilesViewMode) => void };
  filesActive: boolean;
  screenActive: boolean;
  onFiles: () => void;
  onScreen?: () => void;
  folderPicker?: React.ReactNode;
  primary?: React.ReactNode;
  menu: (close: () => void) => React.ReactNode;
  closeHint: string;
  onCollapse: () => void;
  mark: React.ReactNode;
  running?: boolean;
}

/** Desktop context_drawer/header.rs. Both computer types share the same tab and action order. */
export function DrawerHeader({
  fileMenu, filesActive, screenActive, onFiles, onScreen, folderPicker, primary, menu, closeHint, onCollapse, mark, running,
}: DrawerHeaderProps) {
  const { t } = useAdeI18n();
  const [open, setOpen] = useState(false);
  const actionRef = useContext(DrawerActionRef);
  const menuRef = useRef<HTMLDivElement>(null);
  const close = () => setOpen(false);
  useAdeMenuDismiss({ rootRef: menuRef, open, onDismiss: close });
  return <header className="ade-drawer-header">
    <nav className="ade-drawer-tabs" aria-label={t('dr.surfaces')} data-single={!onScreen}>
      {folderPicker ?? <button type="button" className="ade-drawer-tab" data-selected={filesActive}
        aria-pressed={filesActive} onClick={onFiles}>{t('dr.files')}</button>}
      {onScreen && <button type="button" className="ade-drawer-tab" data-selected={screenActive}
        aria-pressed={screenActive} onClick={onScreen}>{t('dr.screen')}</button>}
    </nav>
    <div className="ade-pane-header-spacer" />
    {primary ?? <div className="ade-drawer-primary" ref={actionRef} />}
    <div className="ade-drawer-menu-anchor" ref={menuRef}>
      <button type="button" className="ade-drawer-more-btn" data-active={open || (!filesActive && !screenActive)}
        aria-label={t('dr.computerActions')} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <MoreHorizontal size={15} strokeWidth={1.7} />
      </button>
      {open && <AdeMenu className="ade-drawer-menu" label={t('dr.computerActions')}>
        {fileMenu && <DrawerFileOptions filesView={fileMenu.view} onSelectView={mode => {
          fileMenu.select(mode);
          close();
        }} />}
        {menu(close)}
        <button type="button" className="ade-menu-item" role="menuitem" onClick={() => { close(); onCollapse(); }}>
          <DrawerCollapseIcon size={14} /><span className="ade-menu-item-label">{t('dr.hideRight')}</span>
        </button>
      </AdeMenu>}
    </div>
    <button type="button" className="ade-drawer-computer-chip" aria-label={t('dr.hideRight')}
      title={closeHint} onClick={onCollapse}>
      <span className="ade-drawer-chip-icon">
        <span className="ade-drawer-chip-mark">{mark}</span>
        <span className="ade-drawer-chip-collapse"><DrawerCollapseIcon /></span>
      </span>
      {running && <span className="ade-live-dot" title={t('dr.running')} />}
    </button>
  </header>;
}

/** Exact port of Rust `assets/icons/sidebar-drawer-collapse.svg` (»). */
export function DrawerCollapseIcon({ size = 15 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.65}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      style={{ display: 'block', flexShrink: 0 }}
    >
      <path d="M6.75 7.25 11.5 12l-4.75 4.75" />
      <path d="M12.5 7.25 17.25 12l-4.75 4.75" />
    </svg>
  );
}

/** Exact port of Rust `assets/icons/sidebar-drawer-expand.svg` («). */
export function DrawerExpandIcon({ size = 15 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.65}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      style={{ display: 'block', flexShrink: 0 }}
    >
      <path d="M11.5 7.25 6.75 12l4.75 4.75" />
      <path d="M17.25 7.25 12.5 12l4.75 4.75" />
    </svg>
  );
}
