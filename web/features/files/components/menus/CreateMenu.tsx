'use client';

import { FileGlyphIcon } from '@/components/files/FileIcons';
import { APP_Z_INDEX } from '@/lib/zIndex';
import type { MouseEvent as ReactMouseEvent, ReactNode } from 'react';
import { useLayoutEffect, useRef, useState } from 'react';

export type CreateType =
  | 'folder'
  | 'blank-json'
  | 'blank-markdown'
  | 'import-files'
  | 'import-url'
  | 'import-saas';

export interface CreateMenuProps {
  x: number;
  y: number;
  anchorLeft?: number;
  onClose: () => void;
  onCreateFolder: () => void;
  onCreateBlankJson: () => void;
  onCreateBlankMarkdown: () => void;
  onImportFromFiles: () => void;
  onImportFromUrl: () => void;
}

interface MenuItemProps {
  icon?: ReactNode;
  label: string;
  sublabel?: string;
  onClick?: (e: ReactMouseEvent) => void;
  onMouseEnter?: (e: ReactMouseEvent<HTMLButtonElement>) => void;
  isActive?: boolean;
  hasSubmenu?: boolean;
  disabled?: boolean;
}

function MenuItem({ icon, label, sublabel, onClick, onMouseEnter, isActive, hasSubmenu, disabled }: MenuItemProps) {
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onPointerDown={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!disabled) onClick?.(e);
      }}
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: 8,
        width: 'calc(100% - 8px)',
        height: 32,
        border: 'none',
        appearance: 'none',
        fontFamily: 'inherit',
        padding: '0 12px',
        cursor: disabled ? 'default' : 'pointer',
        color: disabled ? 'var(--po-text-disabled)' : 'var(--po-text)',
        // Was 14px — bumped down to 13px to align with the explorer
        // row context menu and the surrounding tree text. 14px made
        // popup items read as visually heavier than the rows that
        // launched them, which felt off because the popups are a
        // sibling control (not a primary surface).
        fontSize: 13,
        transition: 'background 0.1s',
        background: isActive ? 'var(--po-hover)' : 'transparent',
        borderRadius: 6,
        margin: '0 4px',
        position: 'relative',
        opacity: disabled ? 0.55 : 1,
        textAlign: 'left',
      }}
      onMouseEnter={(e) => {
        if (!disabled) e.currentTarget.style.background = 'var(--po-hover)';
        onMouseEnter?.(e);
      }}
      onMouseLeave={(e) => {
        if (!isActive) e.currentTarget.style.background = 'transparent';
      }}
    >
      {icon && (
        <span style={{
          display: 'flex', width: 14, height: 14, alignItems: 'center', justifyContent: 'center',
          opacity: disabled ? 0.4 : 0.7,
          filter: disabled ? 'grayscale(1)' : undefined,
        }}>
          {icon}
        </span>
      )}
      <span style={{ flex: 1, whiteSpace: 'nowrap' }}>{label}</span>
      {sublabel && <span style={{ fontSize: 11, color: disabled ? 'var(--po-text-disabled)' : 'var(--po-text-subtle)', marginLeft: 8 }}>{sublabel}</span>}
      {hasSubmenu && (
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" style={{ opacity: 0.5 }}>
          <polyline points="9 18 15 12 9 6" />
        </svg>
      )}
    </button>
  );
}

function Divider() {
  return <div style={{ height: 1, background: 'var(--po-border)', margin: '4px 8px' }} />;
}


const iconColor = 'var(--po-text-muted)';

const FolderIcon = () => (
  <FileGlyphIcon name="folder" type="folder" size={16} />
);

const JsonIcon = () => (
  <FileGlyphIcon name="Untitled.json" type="json" size={16} />
);

const MarkdownIcon = () => (
  <FileGlyphIcon name="Untitled.md" type="markdown" size={16} />
);

const UploadIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke={iconColor} strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
    <polyline points="17 8 12 3 7 8" />
    <line x1="12" y1="3" x2="12" y2="15" />
  </svg>
);

// Plug-in icon kept around even though the "New Integration" parent
// row that referenced it has been retired (see comment in the
// connect submenu wrapper below). Treating it as a deletable
// orphan would lose a designed asset that pairs naturally with the
// integrations submenu the moment that entry is reinstated.
export function CreateMenu({
  x,
  y,
  anchorLeft,
  onClose,
  onCreateFolder,
  onCreateBlankJson,
  onCreateBlankMarkdown,
  onImportFromFiles,
  onImportFromUrl,
}: CreateMenuProps) {
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const element = menuRef.current;
    if (!element) return;

    const menuRect = element.getBoundingClientRect();
    const menuWidth = Math.max(menuRect.width, element.offsetWidth);
    const menuHeight = Math.max(menuRect.height, element.offsetHeight);
    const viewportHeight = window.innerHeight;
    const viewportWidth = window.innerWidth;
    const pad = 12;
    let left = anchorLeft ?? x;
    if (left + menuWidth > viewportWidth - pad) {
      left = Math.max(pad, viewportWidth - menuWidth - pad);
    }

    let top = y;
    if (top + menuHeight > viewportHeight - pad) {
      top = Math.max(pad, viewportHeight - menuHeight - pad);
    }

    setPosition({ top, left });
  }, [x, y, anchorLeft]);

  return (
    <div
      ref={menuRef}
      role="menu"
      onPointerDown={(e) => {
        e.stopPropagation();
      }}
      onClick={(e) => {
        e.stopPropagation();
      }}
      style={{
        position: 'fixed',
        top: position?.top ?? y,
        left: position?.left ?? x,
        zIndex: APP_Z_INDEX.popover,
        background: 'var(--po-overlay)',
        backdropFilter: 'blur(20px)',
        border: '1px solid var(--po-border)',
        borderRadius: 8,
        padding: '4px 0',
        minWidth: 176,
        maxHeight: 'calc(100vh - 24px)',
        overflowY: 'auto',
        overflowX: 'hidden',
        boxShadow: '0 8px 32px var(--po-shadow)',
        visibility: position ? 'visible' : 'hidden',
      }}
    >
      <div style={{ padding: '6px 12px 2px', fontSize: 10.5, fontWeight: 500, color: 'var(--po-text-subtle)', letterSpacing: 0 }}>
        Create blank
      </div>

      <MenuItem icon={<FolderIcon />} label="Folder" onClick={() => { onCreateFolder(); onClose(); }} />
      <MenuItem icon={<MarkdownIcon />} label="Markdown" onClick={() => { onCreateBlankMarkdown(); onClose(); }} />
      <MenuItem icon={<JsonIcon />} label="JSON" onClick={() => { onCreateBlankJson(); onClose(); }} />

      <Divider />

      <MenuItem
        icon={<UploadIcon />}
        label="Upload files"
        sublabel="From this device"
        onClick={() => { onImportFromFiles(); onClose(); }}
      />
      <MenuItem
        icon={
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none">
            <circle cx="12" cy="12" r="10" stroke={iconColor} strokeWidth="1.5" />
            <path d="M2 12h20" stroke={iconColor} strokeWidth="1.5" />
            <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" stroke={iconColor} strokeWidth="1.5" />
          </svg>
        }
        label="Import from URL"
        sublabel="One-time import"
        onClick={() => { onImportFromUrl(); onClose(); }}
      />
    </div>
  );
}
