'use client';

import { DeploymentFeature } from '@/contexts/Deployment';

import React from 'react';
import {
  ArrowLeft,
  FolderInput,
  FolderOpen,
  Layers,
  LockKeyhole,
  Monitor,
  PanelLeft,
  RefreshCw,
  Pencil,
  Plus,
  Settings,
  SlidersHorizontal,
  SquarePen,
  Trash2,
  Users,
} from 'lucide-react';
import { usePersonal } from '../personal/navigation';
import { DeleteComputerAction } from '../computer/CloudComputerDeletion';
import { cloudScreenAccess } from '../computer/power';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { AdeSubmenu } from '../menu/AdeSubmenu';
import { AdeFloatingMenu } from '../menu/AdeMenu';
import { cardDisplayTitle, isCardBusy, type ContextMenuState } from './sidebarHelpers';
import { AddToChatMenuItem } from '../chatApps/AddToChatMenuItem';
import type { AddToChatTarget } from '../chatApps/AddToChatDialog';
import type { AdeCard } from '../types';

export interface ShareConfirmTarget {
  cardId: string;
  projectId: string;
  sessionLocalId: string;
  remoteSessionId: string;
  title: string;
}

export { SidebarAccountFooter } from '../settings/AccountMenu';

function SidebarCardContextMenu({
  card,
  x,
  y,
  onClose,
  onStartRename,
  onRequestShare,
}: {
  card: AdeCard;
  x: number;
  y: number;
  onClose: () => void;
  onStartRename: (id: string, draft: string) => void;
  onRequestShare: (target: ShareConfirmTarget) => void;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState, pool, machines, userId, getSessionStatus } = useAdeRuntime();
  const machine = machines.find(m => m.id === card.projectId);
  const primary = card.sessions.find(s => s.id === card.focusedSessionId) ?? card.sessions[0];
  const canToggleVis =
    Boolean(machine?.isTeamSpace) &&
    Boolean(primary?.remoteSessionId) &&
    (!primary?.ownerUserId || primary.ownerUserId === userId);
  const otherSpaces = libraryState.spaces.filter(
    s => s.projectId === card.projectId && s.id !== card.spaceId,
  );
  const busy = isCardBusy(card, getSessionStatus);

  return (
    <AdeFloatingMenu x={x} y={y} label={t('sb.moreActions')} onDismiss={onClose}>
      <button
        type="button"
        role="menuitem"
        className="ade-menu-item"
        onClick={() => {
          onStartRename(card.id, cardDisplayTitle(card));
          onClose();
        }}
      >
        <Pencil size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('sb.rename')}</span>
      </button>

      <AdeSubmenu icon={<FolderInput size={14} strokeWidth={1.7} />} label={t('sb.moveTo')}>
        {otherSpaces.map(sp => (
          <button
            key={sp.id}
            type="button"
            role="menuitem"
            className="ade-menu-item"
            onClick={() => {
              library.moveCardToSpace(card.id, sp.id);
              onClose();
            }}
          >
            <FolderInput size={13} strokeWidth={1.7} />
            <span className="ade-menu-item-label">{sp.name}</span>
          </button>
        ))}
        {card.spaceId && (
          <button
            type="button"
            role="menuitem"
            className="ade-menu-item"
            onClick={() => {
              library.moveCardToSpace(card.id, null);
              onClose();
            }}
          >
            <ArrowLeft size={13} strokeWidth={1.7} />
            <span className="ade-menu-item-label">{t('sb.moveOut')}</span>
          </button>
        )}
        {(otherSpaces.length > 0 || card.spaceId) && <div className="ade-menu-divider" />}
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            const sp = library.createSessionGroup(card.projectId, t('sb.newSpace'), card.id);
            onStartRename(sp.id, sp.name);
            onClose();
          }}
        >
          <Layers size={13} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('sb.newSpaceMore')}</span>
        </button>
      </AdeSubmenu>

      {canToggleVis && primary?.remoteSessionId && (
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            if (primary.visibility === 'project') {
              void pool.updateVisibility(
                primary.id,
                card.projectId,
                primary.remoteSessionId!,
                'private',
              );
            } else {
              onRequestShare({
                cardId: card.id,
                projectId: card.projectId,
                sessionLocalId: primary.id,
                remoteSessionId: primary.remoteSessionId!,
                title: cardDisplayTitle(card),
              });
            }
            onClose();
          }}
        >
          {primary.visibility === 'project' ? (
            <LockKeyhole size={14} strokeWidth={1.7} />
          ) : (
            <Users size={14} strokeWidth={1.7} />
          )}
          <span className="ade-menu-item-label">
            {primary.visibility === 'project' ? t('sb.lockOnlyMe') : t('sb.shareTeam')}
          </span>
        </button>
      )}

      <div className="ade-menu-divider" />
      <button
        type="button"
        role="menuitem"
        className="ade-menu-item ade-menu-item-danger"
        disabled={busy}
        onClick={() => {
          if (busy) return;
          library.deleteCard(card.id);
          onClose();
        }}
      >
        <Trash2 size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('delete')}</span>
        {busy && <span className="ade-menu-item-detail">{t('sb.stillRunning')}</span>}
      </button>
    </AdeFloatingMenu>
  );
}

function PersonalComputerMenu({ menu, onClose }: {
  menu: Extract<ContextMenuState, { kind: 'computer' }>;
  onClose: () => void;
}) {
  const { t } = useAdeI18n();
  const { library, refreshMachines } = useAdeRuntime();
  const { active } = usePersonal();
  if (!active || active.computer.registrationId !== menu.registrationId) return null;
  const offline = active.computer.status === 'offline';
  const item = (label: string, Icon: typeof FolderOpen, action: () => void) => (
    <button type="button" className="ade-menu-item" role="menuitem" onClick={() => { onClose(); action(); }}>
      <Icon size={14} strokeWidth={1.7} />
      <span className="ade-menu-item-label">{label}</span>
    </button>
  );
  return <AdeFloatingMenu x={menu.x} y={menu.y} label={active.computer.name} onDismiss={onClose}>
    {item(t('sb.openFiles'), FolderOpen, () => active.reveal('files'))}
    {item(t('sb.openScreen'), Monitor, () => active.reveal('screen'))}
    <div className="ade-menu-divider" />
    {item(t(offline ? 'device.refreshStatus' : 'device.refresh'), RefreshCw, () => {
      if (offline) void refreshMachines();
      else if (active.client) active.refresh();
      else active.reconnect();
    })}
    {active.client && item(t('device.refreshModels'), Layers, active.refreshProviders)}
    {item(t('sb.hide'), PanelLeft, () => library.setSidebarCollapsed(true))}
  </AdeFloatingMenu>;
}

export function SidebarContextMenu({
  menu,
  onClose,
  onStartRename,
  onOpenCustomize,
  onRequestShare,
  onAddToChat,
}: {
  menu: ContextMenuState;
  onClose: () => void;
  onStartRename: (id: string, draft: string) => void;
  onOpenCustomize: (projectId: string, x: number, y: number) => void;
  onRequestShare: (target: ShareConfirmTarget) => void;
  onAddToChat: (target: AddToChatTarget) => void;
}) {
  const { t } = useAdeI18n();
  const { library, libraryState, machines, setNewMachineOpen, getSessionStatus, enterComputer, openNewChat, poolState } = useAdeRuntime();

  if (!menu) return null;

  if (menu.kind === 'computer') return <PersonalComputerMenu menu={menu} onClose={onClose} />;
  if (menu.kind === 'machine') {
    const machine = machines.find(m => m.id === menu.projectId);
    if (!machine) return null;
    return (
      <AdeFloatingMenu x={menu.x} y={menu.y} label={machine.name} onDismiss={onClose}>
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            enterComputer(machine.id, { openSurface: 'files' });
            onClose();
          }}
        >
          <FolderOpen size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('sb.openFiles')}</span>
        </button>
        <DeploymentFeature name="cloudScreen">
          <button
            type="button"
            role="menuitem"
            className="ade-menu-item"
            disabled={!cloudScreenAccess(machine.canRun, poolState.sandbox[machine.id]).available}
            onClick={() => {
              enterComputer(machine.id, { openSurface: 'screen' });
              onClose();
            }}
          >
            <Monitor size={14} strokeWidth={1.7} />
            <span className="ade-menu-item-label">{t('sb.openScreen')}</span>
          </button>
        </DeploymentFeature>
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            enterComputer(machine.id, { openSurface: 'settings' });
            onClose();
          }}
        >
          <Settings size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('sb.computerSettings')}</span>
        </button>
        <AddToChatMenuItem
          projectId={machine.id}
          onPick={platform => {
            onAddToChat({ projectId: machine.id, platform });
            onClose();
          }}
        />
        <div className="ade-menu-divider" />
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            openNewChat(machine.id, null);
            onClose();
          }}
        >
          <SquarePen size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('newChat')}</span>
        </button>
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            const space = library.createSessionGroup(machine.id, t('sb.newSpace'));
            onStartRename(space.id, space.name);
            onClose();
          }}
        >
          <Layers size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('sb.newSpace')}</span>
        </button>
        <DeploymentFeature name="cloudComputers">
          <button
            type="button"
            role="menuitem"
            className="ade-menu-item"
            onClick={() => {
              setNewMachineOpen(true);
              onClose();
            }}
          >
            <Plus size={14} strokeWidth={1.7} />
            <span className="ade-menu-item-label">{t('newCloudMachine')}</span>
          </button>
        </DeploymentFeature>
        <button
          type="button"
          role="menuitem"
          className="ade-menu-item"
          onClick={() => {
            onOpenCustomize(machine.id, menu.x, menu.y);
            onClose();
          }}
        >
          <SlidersHorizontal size={14} strokeWidth={1.7} />
          <span className="ade-menu-item-label">{t('sb.customize')}</span>
        </button>
        <div className="ade-menu-divider" />
        <DeleteComputerAction machine={machine} onCloseMenu={onClose} />
      </AdeFloatingMenu>
    );
  }

  if (menu.kind === 'card') {
    const card = libraryState.cards.find(c => c.id === menu.cardId);
    if (!card) return null;
    return (
      <SidebarCardContextMenu
        card={card}
        x={menu.x}
        y={menu.y}
        onClose={onClose}
        onStartRename={onStartRename}
        onRequestShare={onRequestShare}
      />
    );
  }

  const space = libraryState.spaces.find(s => s.id === menu.spaceId);
  if (!space) return null;
  const spaceBusy = libraryState.cards.some(
    c => c.spaceId === space.id && isCardBusy(c, getSessionStatus),
  );
  return (
    <AdeFloatingMenu x={menu.x} y={menu.y} label={space.name} onDismiss={onClose}>
      <button
        type="button"
        role="menuitem"
        className="ade-menu-item"
        onClick={() => {
          openNewChat(space.projectId, space.id);
          onClose();
        }}
      >
        <SquarePen size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('sb.newChatHere')}</span>
      </button>
      <button
        type="button"
        role="menuitem"
        className="ade-menu-item"
        onClick={() => {
          onStartRename(space.id, space.name);
          onClose();
        }}
      >
        <Pencil size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('sb.rename')}</span>
      </button>
      <button
        type="button"
        role="menuitem"
        className="ade-menu-item ade-menu-item-danger"
        disabled={spaceBusy}
        onClick={() => {
          if (spaceBusy) return;
          library.deleteSessionGroup(space.id);
          onClose();
        }}
      >
        <Trash2 size={14} strokeWidth={1.7} />
        <span className="ade-menu-item-label">{t('sb.deleteSpace')}</span>
        {spaceBusy && <span className="ade-menu-item-detail">{t('sb.stillRunning')}</span>}
      </button>
    </AdeFloatingMenu>
  );
}

export function SidebarShareConfirmModal({
  target,
  onCancel,
  onConfirm,
}: {
  target: ShareConfirmTarget;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useAdeI18n();
  return (
    <div className="ade-modal-backdrop" onClick={onCancel}>
      <div
        role="dialog"
        aria-modal="true"
        className="ade-confirm-dialog"
        onClick={e => e.stopPropagation()}
      >
        <h3 className="ade-confirm-title">{t('sb.shareTitle')}</h3>
        <p className="ade-confirm-desc">{t('sb.shareDesc', { title: target.title })}</p>
        <div className="ade-confirm-actions">
          <button type="button" className="ade-btn ade-btn-secondary" onClick={onCancel}>
            {t('cancel')}
          </button>
          <button type="button" className="ade-btn ade-btn-primary" onClick={onConfirm}>
            {t('sb.shareTeam')}
          </button>
        </div>
      </div>
    </div>
  );
}
