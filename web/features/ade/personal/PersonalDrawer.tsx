import { useEffect, useRef, useState } from 'react';
import { Check, ChevronDown, RotateCw } from 'lucide-react';
import type { NodeInfo } from '@/lib/contentTreeApi';
import { HostSkeleton } from './HostSkeleton';
import { PersonalComputerMark } from '../computer/PersonalComputer';
import { DrawerActionTarget, DrawerHeader, DrawerSearchButton, DrawerCollapseIcon, DrawerExpandIcon } from '../drawer/DrawerHeader';
import { DrawerFileOptions } from '../drawer/ContextDrawerHeader';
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

function FolderPicker({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { host, folder, chooseFolder } = workspace;
  const [open, toggle] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useAdeMenuDismiss({ rootRef, open, onDismiss: () => toggle(false) });
  return <div ref={rootRef}>
    <button type="button" className="ade-drawer-tab" data-selected="true" aria-pressed="true"
      aria-haspopup="menu" aria-expanded={open} onClick={() => toggle(!open)}>
      {t('dr.files')}<ChevronDown size={13} />
    </button>
    {open && <AdeMenu className="ade-drawer-menu" style={{ left: 8 }} label={t('device.folders')}>
      {host.folders.map(item => <button type="button" className="ade-menu-item" key={item.id}
        role="menuitemradio" aria-checked={item.id === folder?.id} onClick={() => {
          toggle(false);
          chooseFolder(item.id);
        }}>
        <span className="ade-menu-item-label">{item.name}</span>
        {item.id === folder?.id && <Check size={13} />}
      </button>)}
    </AdeMenu>}
  </div>;
}

function PersonalDrawerHeader({ workspace, actionRef, refresh, toggleSearch, searching }: {
  workspace: HostWorkspace; actionRef: React.Ref<HTMLDivElement>; refresh: () => void; toggleSearch?: () => void; searching: boolean;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState } = useAdeRuntime();
  const { drawer, host, reveal } = workspace;
  const close = () => reveal(null);
  const files = drawer === 'files' && host.status !== 'offline';
  return <DrawerHeader
    filesActive={drawer === 'files'}
    screenActive={drawer === 'screen'}
    onFiles={() => reveal('files')}
    onScreen={() => reveal('screen')}
    folderPicker={files && host.folders.length > 1 ? <FolderPicker workspace={workspace} /> : null}
    primary={files && toggleSearch ? <DrawerSearchButton active={searching} onClick={toggleSearch} />
      : <div className="ade-drawer-primary" ref={actionRef} />}
    closeHint={host.name + ' · ' + t('dr.hideRightShortcut')}
    onCollapse={close}
    mark={<PersonalComputerMark host={host} />}
    menu={dismiss => <AdeMenu className="ade-drawer-menu" label={t('dr.computerActions')}>
      {files && <>
        <DrawerFileOptions filesView={libraryState.drawer.filesView} onSelectView={mode => {
          library.setFilesView(mode);
          dismiss();
        }} />
        <button type="button" className="ade-menu-item" role="menuitem" onClick={() => { dismiss(); refresh(); }}>
          <RotateCw size={14} /><span className="ade-menu-item-label">{t('dr.refresh')}</span>
        </button>
      </>}
      <button type="button" className="ade-menu-item" role="menuitem" onClick={close}>
        <DrawerCollapseIcon size={14} /><span className="ade-menu-item-label">{t('dr.hideRight')}</span>
      </button>
    </AdeMenu>}
  />;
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
  const [actionTarget, setActionTarget] = useState<HTMLDivElement | null>(null);
  const [visited, setVisited] = useState(false);
  const [query, search] = useState<string | null>(null);
  const [file, select] = useState<NodeInfo>();
  const [revision, refresh] = useState(0);
  useEffect(() => { if (drawer === 'files') setVisited(true); }, [drawer]);
  return <aside className="ade-drawer po-host-drawer" data-offline={offline || undefined} aria-label={t('device.drawer')}>
    {drawer && <PersonalDrawerHeader actionRef={setActionTarget} workspace={workspace} refresh={() => refresh(n => n + 1)}
      searching={query !== null} toggleSearch={file || offline ? undefined : () => search(query === null ? '' : null)} />}
    <div className="ade-drawer-body">
      {visited && folder && client && <div hidden={drawer !== 'files'} className="ade-drawer-surface-stage">
        <PersonalFiles client={client} rootName={folder.name} revision={revision}
          file={file} select={select} query={query} search={search} />
      </div>}
      {drawer === 'screen' && caller && <DrawerActionTarget.Provider value={actionTarget}>
        <PersonalScreen caller={caller} registration={host.registrationId} />
      </DrawerActionTarget.Provider>}
      <DrawerPlaceholder workspace={workspace} />
    </div>
  </aside>;
}
