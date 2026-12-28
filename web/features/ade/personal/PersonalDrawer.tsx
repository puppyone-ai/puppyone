import { useDeployment } from '@/contexts/Deployment';
import { useEffect, useRef, useState } from 'react';
import { Check, ChevronDown, RotateCw } from 'lucide-react';
import type { NodeInfo } from '@/client/application/repository/published';
import { PersonalSkeleton } from './PersonalSkeleton';
import { PersonalComputerMark } from '../computer/PersonalComputer';
import { DrawerFrame, DrawerHeader, DrawerSearchButton, DrawerToggle } from '../drawer/DrawerHeader';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { AdeMenu, useAdeMenuDismiss } from '../menu/AdeMenu';
import type { PersonalWorkspaceState } from './navigation';
import { PersonalFiles } from './PersonalFiles';
import { PersonalScreen } from './PersonalScreen';

export function PersonalDrawerToggle({ computer, onClick }: Pick<PersonalWorkspaceState, 'computer'> & { onClick: () => void }) {
  const { t } = useAdeI18n();
  return <DrawerToggle label={t('device.drawer')} hint={computer.name + ' · ' + t('device.drawer')} onClick={onClick}>
    <PersonalComputerMark computer={computer} />
  </DrawerToggle>;
}

function FolderPicker({ workspace }: { workspace: PersonalWorkspaceState }) {
  const { t } = useAdeI18n();
  const { computer, folder, chooseFolder } = workspace;
  const [open, toggle] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useAdeMenuDismiss({ rootRef, open, onDismiss: () => toggle(false) });
  return <div ref={rootRef}>
    <button type="button" className="ade-drawer-tab" data-selected="true" aria-pressed="true"
      aria-haspopup="menu" aria-expanded={open} onClick={() => toggle(!open)}>
      {t('dr.files')}<ChevronDown size={13} />
    </button>
    {open && <AdeMenu className="ade-drawer-menu" style={{ left: 8 }} label={t('device.folders')}>
      {computer.folders.map(item => <button type="button" className="ade-menu-item" key={item.id}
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

function PersonalDrawerHeader({ workspace, refresh, toggleSearch, searching }: {
  workspace: PersonalWorkspaceState; refresh: () => void; toggleSearch?: () => void; searching: boolean;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState } = useAdeRuntime();
  const { screenRelay } = useDeployment();
  const { drawer, computer, reveal } = workspace;
  const close = () => reveal(null);
  const files = drawer === 'files' && computer.status !== 'offline';
  return <DrawerHeader
    filesActive={drawer === 'files'}
    screenActive={drawer === 'screen'}
    onFiles={() => reveal('files')}
    onScreen={screenRelay && !computer.screenDisabled ? () => reveal('screen') : undefined}
    folderPicker={files && computer.folders.length > 1 ? <FolderPicker workspace={workspace} /> : null}
    fileMenu={files ? { view: libraryState.drawer.filesView, select: mode => library.setFilesView(mode) } : undefined}
    primary={files && toggleSearch ? <DrawerSearchButton active={searching} onClick={toggleSearch} /> : null}
    closeHint={computer.name + ' · ' + t('dr.hideRightShortcut')}
    onCollapse={close}
    mark={<PersonalComputerMark computer={computer} />}
    menu={dismiss => files && <button type="button" className="ade-menu-item" role="menuitem"
      onClick={() => { dismiss(); refresh(); }}>
      <RotateCw size={14} /><span className="ade-menu-item-label">{t('dr.refresh')}</span>
    </button>}
  />;
}

function DrawerPlaceholder({ workspace }: { workspace: PersonalWorkspaceState }) {
  const { t } = useAdeI18n();
  const { computer, drawer, folder, error, caller, client } = workspace;
  if (!drawer) return null;
  if (computer.status === 'offline') return <div className="po-server-unavailable">
    <span>{computer.name}</span>
    <span>{t(drawer === 'files' ? 'dr.files' : 'dr.screen')}</span>
  </div>;
  if (drawer === 'screen' && computer.screenDisabled) {
    return <div className="ade-drawer-empty" role="status">{t('device.screenDisabled')}</div>;
  }
  if (drawer === 'screen' ? caller : client && folder) return null;
  if (error || (!folder && drawer === 'files')) {
    return <div className="ade-drawer-empty" role="status">{t(error ?? 'device.empty')}</div>;
  }
  return <PersonalSkeleton kind={drawer === 'screen' ? 'screen' : 'preview'} />;
}

export function PersonalDrawer({ workspace }: { workspace: PersonalWorkspaceState }) {
  const { t } = useAdeI18n();
  const { caller, client, computer, drawer, folder } = workspace;
  const offline = computer.status === 'offline';
  const [visited, setVisited] = useState(false);
  const [query, search] = useState<string | null>(null);
  const [file, select] = useState<NodeInfo>();
  const [revision, refresh] = useState(0);
  useEffect(() => { if (drawer === 'files') setVisited(true); }, [drawer]);
  return <DrawerFrame label={t('device.drawer')} offline={offline}
    header={drawer && <PersonalDrawerHeader workspace={workspace} refresh={() => refresh(n => n + 1)}
      searching={query !== null} toggleSearch={file || offline ? undefined : () => search(query === null ? '' : null)} />}>
      {visited && folder && client && <div hidden={drawer !== 'files'} className="ade-drawer-surface-stage">
        <PersonalFiles client={client} rootName={folder.name} revision={revision}
          file={file} select={select} query={query} search={search} />
      </div>}
      {drawer === 'screen' && !computer.screenDisabled && caller && <PersonalScreen
        caller={caller} registration={computer.registrationId} allowControl={!computer.screenControlDisabled} />}
      <DrawerPlaceholder workspace={workspace} />
  </DrawerFrame>;
}
