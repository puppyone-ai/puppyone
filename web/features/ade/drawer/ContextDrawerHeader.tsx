'use client';

import { useDeployment } from '@/contexts/Deployment';
import React from 'react';
import {
  Check,
  History,
  Monitor,
  Settings,
  Shield,
  SlidersHorizontal,
} from 'lucide-react';
import { ComputerMark } from '../computer/ComputerMark';
import { cloudScreenAccess, computerPower } from '../computer/power';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { DrawerHeader, DrawerToggle } from './DrawerHeader';

function DrawerActionsMenu({
  historyActive,
  accessActive,
  settingsActive,
  screenNeedsActivate,
  canManage,
  onOpenSurface,
  onOpenProjectSettings,
}: {
  historyActive: boolean;
  accessActive: boolean;
  settingsActive: boolean;
  screenNeedsActivate: boolean;
  canManage: boolean;
  onOpenSurface: (surface: 'history' | 'access' | 'settings' | 'screen') => void;
  onOpenProjectSettings: () => void;
}) {
  const { t } = useAdeI18n();
  return (
    <>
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
    </>
  );
}

/**
 * The closed drawer's toggle in the bench band: the computer's mark, which
 * turns into « on hover (desktop `agent_bench/header.rs`).
 */
export function DrawerToggleChip() {
  const { t } = useAdeI18n();
  const { library, pool, poolState, dark, activeMachine, getIdentity, getMachineSummary } = useAdeRuntime();
  if (!activeMachine) return null;
  const identity = getIdentity(activeMachine.id);
  const summary = getMachineSummary(activeMachine.id);
  const live = (poolState.agentCompute?.[activeMachine.id] ?? pool.getComputeState(activeMachine.id)).status === 'live';
  return <DrawerToggle label={t('shell.showRight')} hint={t('shell.showRightShortcut')} live={live}
    onClick={() => library.setDrawerOpen(true)}>
    <ComputerMark shape={identity.shape} color={identity.color} size={18} dark={dark} busy={summary.running > 0} />
  </DrawerToggle>;
}

export function ContextDrawerHeader({
  onOpenProjectSettings,
}: {
  onOpenProjectSettings: () => void;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState, poolState, pool, dark, activeMachine, getIdentity, getMachineSummary } = useAdeRuntime();
  const { cloudScreen } = useDeployment();
  if (!activeMachine) return null;

  const { id } = activeMachine;
  const identity = getIdentity(id);
  const power = computerPower(poolState.agentCompute?.[id] ?? pool.getComputeState(id));
  const screen = cloudScreenAccess(activeMachine.canRun, poolState.sandbox[id]);
  const { surface } = libraryState.drawer;
  const screenActive = surface === 'screen';
  const showScreen = cloudScreen && (screenActive || screen.available);
  const collapse = () => library.setDrawerOpen(false);
  return <DrawerHeader
    filesActive={surface === 'files' || surface === 'preview' || surface === 'browser'}
    screenActive={screenActive}
    onFiles={() => library.openDrawerSurface('files')}
    onScreen={showScreen ? () => library.openDrawerSurface('screen') : undefined}
    fileMenu={surface === 'files' ? { view: libraryState.drawer.filesView, select: mode => library.setFilesView(mode) } : undefined}
    mark={<ComputerMark shape={identity.shape} color={identity.color} size={18} dark={dark}
      busy={getMachineSummary(id).running > 0} />}
    closeHint={[identity.name || activeMachine.name, t(`pc.${power}`), t('dr.hideRightShortcut')].join(' · ')}
    running={power === 'awake'}
    onCollapse={collapse}
    menu={close => <DrawerActionsMenu
      historyActive={surface === 'history'}
      accessActive={surface === 'access'}
      settingsActive={surface === 'settings'}
      screenNeedsActivate={screen.needsActivation}
      canManage={activeMachine.canManage}
      onOpenSurface={next => {
        library.openDrawerSurface(next);
        close();
      }}
      onOpenProjectSettings={() => { close(); onOpenProjectSettings(); }}
    />}
  />;
}
