'use client';

import React, { useState } from 'react';
import {
  Check,
  History,
  LayoutGrid,
  List,
  ListTree,
  Monitor,
  Settings,
  Shield,
  SlidersHorizontal,
} from 'lucide-react';
import { ComputerMark } from '../computer/ComputerMark';
import { cloudScreenAccess, computerPower } from '../computer/power';
import { useAdeRuntime } from '../store/adeRuntime';
import { updateWorkspacePreferences, useWorkspacePreferences, type AdeFilesViewMode } from '@/lib/workspacePreferences';
import { useAdeI18n } from '../i18n';
import { AdeMenu } from '../menu/AdeMenu';
import { DrawerCollapseIcon, DrawerExpandIcon, DrawerHeader } from './DrawerHeader';

export function DrawerFileOptions({ filesView, onSelectView }: {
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

function DrawerActionsMenu({
  fileMenu,
  filesView,
  historyActive,
  accessActive,
  settingsActive,
  screenNeedsActivate,
  canManage,
  onSelectView,
  onOpenSurface,
  onOpenProjectSettings,
  onCollapse,
}: {
  fileMenu: boolean;
  filesView: AdeFilesViewMode;
  historyActive: boolean;
  accessActive: boolean;
  settingsActive: boolean;
  screenNeedsActivate: boolean;
  canManage: boolean;
  onSelectView: (mode: AdeFilesViewMode) => void;
  onOpenSurface: (surface: 'history' | 'access' | 'settings' | 'screen') => void;
  onOpenProjectSettings: () => void;
  onCollapse: () => void;
}) {
  const { t } = useAdeI18n();
  return (
    <AdeMenu
      className="ade-drawer-menu"
      label={t('dr.computerActions')}
    >
      {fileMenu && <DrawerFileOptions filesView={filesView} onSelectView={onSelectView} />}
      <button type="button" role="menuitem" className="ade-menu-item" onClick={() => onOpenSurface('history')}>
        <History size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('dr.history')}</span>
        {historyActive && <Check size={13} strokeWidth={2} />}
      </button>
      <button type="button" role="menuitem" className="ade-menu-item" onClick={() => onOpenSurface('access')}>
        <Shield size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('dr.access')}</span>
        {accessActive && <Check size={13} strokeWidth={2} />}
      </button>
      <button type="button" role="menuitem" className="ade-menu-item" onClick={() => onOpenSurface('settings')}>
        <Settings size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('dr.machineSettings')}</span>
        {settingsActive && <Check size={13} strokeWidth={2} />}
      </button>
      {(screenNeedsActivate || canManage) && <div className="ade-menu-divider" />}
      {screenNeedsActivate && (
        <button type="button" role="menuitem" className="ade-menu-item" onClick={() => onOpenSurface('screen')}>
          <Monitor size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('dr.activateScreen')}</span>
        </button>
      )}
      {canManage && (
        <button type="button" role="menuitem" className="ade-menu-item" onClick={onOpenProjectSettings}>
          <SlidersHorizontal size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('dr.projectSettings')}</span>
        </button>
      )}
      <div className="ade-menu-divider" />
      <button type="button" role="menuitem" className="ade-menu-item" onClick={onCollapse}>
        <DrawerCollapseIcon size={14} />
        <span className="ade-menu-item-label">{t('dr.hideRight')}</span>
      </button>
    </AdeMenu>
  );
}

/**
 * The closed drawer's toggle in the bench band: the computer's mark, which
 * turns into « on hover (desktop `agent_bench/header.rs`).
 */
export function DrawerToggleChip() {
  const { t } = useAdeI18n();
  const { library, pool, poolState, dark, activeMachine, getIdentity, getMachineSummary } = useAdeRuntime();
  const [hovered, setHovered] = useState(false);
  if (!activeMachine) return null;
  const identity = getIdentity(activeMachine.id);
  const summary = getMachineSummary(activeMachine.id);
  const live = (poolState.agentCompute?.[activeMachine.id] ?? pool.getComputeState(activeMachine.id)).status === 'live';
  return (
    <button
      type="button"
      className="ade-drawer-expand-chip ade-chrome-trigger-enter"
      aria-label={t('shell.showRight')}
      title={t('shell.showRightShortcut')}
      data-hovered={hovered ? 'true' : 'false'}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onClick={() => {
        setHovered(false);
        library.setDrawerOpen(true);
      }}
    >
      <span className="ade-expand-chip-layer" data-visible={hovered ? 'false' : 'true'}>
        <ComputerMark
          shape={identity.shape}
          color={identity.color}
          size={18}
          dark={dark}
          busy={summary.running > 0}
        />
      </span>
      <span className="ade-expand-chip-layer" data-visible={hovered ? 'true' : 'false'}>
        <DrawerExpandIcon size={15} />
      </span>
      {live && <span className="ade-expand-corner-dot" data-hidden={hovered ? 'true' : 'false'} />}
    </button>
  );
}

export function ContextDrawerHeader({
  onOpenProjectSettings, actionRef,
}: {
  onOpenProjectSettings: () => void;
  actionRef: React.Ref<HTMLDivElement>;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState, poolState, pool, dark, activeMachine, getIdentity, getMachineSummary } = useAdeRuntime();
  if (!activeMachine) return null;

  const { id } = activeMachine;
  const identity = getIdentity(id);
  const power = computerPower(poolState.agentCompute?.[id] ?? pool.getComputeState(id));
  const screen = cloudScreenAccess(activeMachine.canRun, poolState.sandbox[id]);
  const { surface, filesView } = libraryState.drawer;
  const screenActive = surface === 'screen';
  const showScreen = screenActive || screen.available;
  const collapse = () => library.setDrawerOpen(false);
  return <DrawerHeader
    filesActive={surface === 'files' || surface === 'preview' || surface === 'browser'}
    screenActive={screenActive}
    onFiles={() => library.openDrawerSurface('files')}
    onScreen={showScreen ? () => library.openDrawerSurface('screen') : undefined}
    primary={<div className="ade-drawer-primary" ref={actionRef} />}
    mark={<ComputerMark shape={identity.shape} color={identity.color} size={18} dark={dark}
      busy={getMachineSummary(id).running > 0} />}
    closeHint={[identity.name || activeMachine.name, t(`pc.${power}`), t('dr.hideRightShortcut')].join(' · ')}
    running={power === 'awake'}
    onCollapse={collapse}
    menu={close => <DrawerActionsMenu
      fileMenu={surface === 'files'}
      filesView={filesView}
      historyActive={surface === 'history'}
      accessActive={surface === 'access'}
      settingsActive={surface === 'settings'}
      screenNeedsActivate={screen.needsActivation}
      canManage={activeMachine.canManage}
      onSelectView={mode => {
        library.setFilesView(mode);
        library.openDrawerSurface('files');
        close();
      }}
      onOpenSurface={next => {
        library.openDrawerSurface(next);
        close();
      }}
      onOpenProjectSettings={() => { close(); onOpenProjectSettings(); }}
      onCollapse={collapse}
    />}
  />;
}
