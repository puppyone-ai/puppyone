import { useEffect, useRef, useState } from 'react';
import { Check, ChevronDown, MoreHorizontal, RotateCw, Search } from 'lucide-react';
import type { NodeInfo } from '@/lib/contentTreeApi';
import { HostSkeleton } from './HostSkeleton';
import { PersonalComputerMark } from '../computer/PersonalComputer';
import { DrawerCollapseIcon, DrawerExpandIcon, DrawerFileOptions } from '../drawer/ContextDrawerHeader';
import { useAdeI18n } from '../i18n';
import { AdeMenu, useAdeMenuDismiss } from '../menu/AdeMenu';
import { useAdeRuntime } from '../store/adeRuntime';
import type { HostWorkspace } from './navigation';
import { PersonalFiles } from './PersonalFiles';
import { PersonalScreen } from './PersonalScreen';

export function PersonalDrawerToggle({ host, onClick }: Pick<HostWorkspace, 'host'> & { onClick: () => void }) {
  const { t } = useAdeI18n();
  const [hover, setHover] = useState(false);
  return <button type="button" className="ade-drawer-expand-chip ade-chrome-trigger-enter"
    title={host.name + ' · ' + t('device.drawer')} aria-label={t('device.drawer')}
    onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)} onClick={onClick}>
    <span className="ade-expand-chip-layer" data-visible={!hover}><PersonalComputerMark host={host} /></span>
    <span className="ade-expand-chip-layer" data-visible={hover}><DrawerExpandIcon /></span>
  </button>;
}

function ResourceTabs({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { drawer, reveal, host, folder, chooseFolder } = workspace;
  const [open, toggle] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useAdeMenuDismiss({ rootRef, open, onDismiss: () => toggle(false) });
  const multiple = drawer === 'files' && host.status !== 'offline' && host.folders.length > 1;
  return <nav className="ade-drawer-tabs" aria-label={t('dr.surfaces')}>
    <div ref={rootRef}>
      <button type="button" className="ade-drawer-tab" data-selected={drawer === 'files'}
        aria-pressed={drawer === 'files'} aria-haspopup={multiple ? 'menu' : undefined}
        aria-expanded={multiple ? open : undefined}
        onClick={() => multiple ? toggle(!open) : reveal('files')}>
        {t('dr.files')}{multiple && <ChevronDown size={13} />}
      </button>
      {multiple && open && <AdeMenu className="ade-drawer-menu" style={{ left: 8 }} label={t('device.folders')}>
        {host.folders.map(item => <button type="button" className="ade-menu-item" key={item.id}
          role="menuitemradio" aria-checked={item.id === folder?.id} onClick={() => {
            toggle(false);
            chooseFolder(item.id);
          }}>
          <span className="ade-menu-item-label">{item.name}</span>
          {item.id === folder?.id && <Check size={13} />}
        </button>)}
      </AdeMenu>}
    </div>
    <button type="button" className="ade-drawer-tab" data-selected={drawer === 'screen'}
      aria-pressed={drawer === 'screen'} onClick={() => reveal('screen')}>{t('dr.screen')}</button>
  </nav>;
}

function DrawerHeader({ workspace, refresh, toggleSearch, searching }: {
  workspace: HostWorkspace; refresh: () => void; toggleSearch?: () => void; searching: boolean;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState } = useAdeRuntime();
  const { drawer, host, reveal } = workspace;
  const [open, toggle] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const close = () => reveal(null);
  useAdeMenuDismiss({ rootRef, open, onDismiss: () => toggle(false) });
  return <header className="ade-drawer-header">
    <ResourceTabs workspace={workspace} />
    <div className="ade-pane-header-spacer" />
    {drawer === 'files' && toggleSearch && <button type="button" className="ade-subbar-icon-btn"
      aria-pressed={searching} aria-label={t('dr.searchFiles')} title={t('dr.searchFiles')} onClick={toggleSearch}>
      <Search size={15} strokeWidth={1.5} />
    </button>}
    <div className="ade-drawer-menu-anchor" ref={rootRef}>
      <button type="button" className="ade-drawer-more-btn" data-active={open} aria-label={t('dr.computerActions')}
        aria-expanded={open} aria-haspopup="menu" onClick={() => toggle(!open)}>
        <MoreHorizontal size={15} strokeWidth={1.7} />
      </button>
      {open && <AdeMenu className="ade-drawer-menu" style={{ right: 8 }} label={t('dr.computerActions')}>
        {drawer === 'files' && host.status !== 'offline' && <>
          <DrawerFileOptions filesView={libraryState.drawer.filesView} onSelectView={mode => {
            library.setFilesView(mode);
            toggle(false);
          }} />
          <button type="button" className="ade-menu-item" role="menuitem" onClick={() => { toggle(false); refresh(); }}>
            <RotateCw size={14} /><span className="ade-menu-item-label">{t('dr.refresh')}</span>
          </button>
        </>}
        <button type="button" className="ade-menu-item" role="menuitem" onClick={close}>
          <DrawerCollapseIcon size={14} /><span className="ade-menu-item-label">{t('dr.hideRight')}</span>
        </button>
      </AdeMenu>}
    </div>
    <button type="button" className="ade-drawer-computer-chip" aria-label={t('dr.hideRight')}
      title={host.name + ' · ' + t('dr.hideRightShortcut')} onClick={close}>
      <span className="ade-drawer-chip-icon">
        <span className="ade-drawer-chip-mark"><PersonalComputerMark host={host} /></span>
        <span className="ade-drawer-chip-collapse"><DrawerCollapseIcon /></span>
      </span>
    </button>
  </header>;
}

function DrawerPlaceholder({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { host, drawer, folder, error, caller, client } = workspace;
  if (!drawer) return null;
  if (host.status === 'offline') return <div className="po-host-unavailable">
    <span>{host.name}</span>
    <span>{t(drawer === 'files' ? 'dr.files' : 'dr.screen')}</span>
  </div>;
  if (drawer === 'screen' ? caller : client && folder) return null;
  if (error || (!folder && drawer === 'files')) {
    return <div className="ade-drawer-empty" role="status">{t(error ?? 'device.empty')}</div>;
  }
  return <HostSkeleton kind={drawer === 'screen' ? 'screen' : 'preview'} />;
}

export function PersonalDrawer({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { caller, client, host, drawer, folder } = workspace;
  const offline = host.status === 'offline';
  const [visited, setVisited] = useState(false);
  const [query, search] = useState<string | null>(null);
  const [file, select] = useState<NodeInfo>();
  const [revision, refresh] = useState(0);
  useEffect(() => { if (drawer === 'files') setVisited(true); }, [drawer]);
  return <aside className="ade-drawer po-host-drawer" data-offline={offline || undefined} aria-label={t('device.drawer')}>
    {drawer && <DrawerHeader workspace={workspace} refresh={() => refresh(n => n + 1)}
      searching={query !== null} toggleSearch={file || offline ? undefined : () => search(query === null ? '' : null)} />}
    <div className="ade-drawer-body">
      {visited && folder && client && <div hidden={drawer !== 'files'} className="ade-drawer-surface-stage">
        <PersonalFiles client={client} rootName={folder.name} revision={revision}
          file={file} select={select} query={query} search={search} />
      </div>}
      {drawer === 'screen' && caller && <PersonalScreen caller={caller} registration={host.registrationId} />}
      <DrawerPlaceholder workspace={workspace} />
    </div>
  </aside>;
}
