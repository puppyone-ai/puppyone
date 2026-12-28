'use client';

import { DirectoryNotice, DirectoryRetry } from '../computer/DirectoryNotice';
import { DeploymentFeature } from '@/contexts/Deployment';
import { overviewEnabled } from '../store/overview';
import type { ComputerTarget } from '../computer/useComputerTarget';
import { usePersonal } from '../personal/navigation';
import { SidebarScroll } from './SidebarScroll';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { LayoutGrid, Plus, Search, SquarePen, X } from 'lucide-react';
import { useWorkspacePreferences } from '@/lib/workspacePreferences';
import { isCardListed } from '../store/libraryStore';
import { useAdeRuntime } from '../store/adeRuntime';
import { ComputerCustomizePopover } from '../computer/ComputerCustomizePopover';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import {
  CreatingMachineRow,
  SidebarMachineGroup,
  SidebarMachineHeading,
} from './SidebarMachineGroup';
import {
  PersonalSection,
  SidebarComputerGridLayout,
  SidebarComputerRailLayout,
  SidebarSectionsLayout,
} from './SidebarLayouts';
import {
  SidebarAccountFooter,
  SidebarContextMenu,
  SidebarDeleteMachineModal,
  SidebarShareConfirmModal,
  type ShareConfirmTarget,
} from './SidebarMenus';
import {
  cardMatchesQuery,
  parsePaneDragPayload,
  toggleMenu,
  type CardDropPosition,
  type ContextMenuState,
} from './sidebarHelpers';
import type { AdeCard, CloudMachineCatalogItem } from '../types';
import { AddToChatDialog, type AddToChatTarget } from '../chatApps/AddToChatDialog';
import { useAdeI18n } from '../i18n';
import { isComposingKey } from '../keys';
import { SidebarTopBar, newChatShortcut, useNewChat } from './SidebarChrome';

function HistoryStatus() {
  const { t } = useAdeI18n();
  const { homeState, machines, poolState, pool } = useAdeRuntime();
  if (!overviewEnabled || homeState.view !== 'home') return null;
  const failed = machines.filter(m => poolState.sessionsError?.[m.id]);
  if (failed.length) {
    return (
      <button type="button" className="ade-menu-item" onClick={() => {
        for (const machine of failed) void pool.syncMachineSessions(machine.id, true);
      }}>
        {t('sb.retryChats', { count: failed.length })}
      </button>
    );
  }
  if (!machines.some(m => !m.sessionsLoaded)) return null;
  return <div role="status" className="ade-history-status">{t('sb.loadingChats')}</div>;
}

function computePinnedMachineHeader(
  el: HTMLDivElement,
): { machineId: string; pushY: number } | null {
  const scrollTop = el.scrollTop;
  if (scrollTop < 10) return null;
  const blocks = el.querySelectorAll<HTMLElement>('[data-ade-machine-block]');
  let nextPinned: { machineId: string; pushY: number } | null = null;
  for (const block of blocks) {
    const id = block.dataset.adeMachineBlock;
    if (!id) continue;
    const headerTop = block.offsetTop;
    const blockBottom = headerTop + block.offsetHeight;
    if (headerTop < scrollTop && blockBottom > scrollTop && block.offsetHeight > 44) {
      const remaining = blockBottom - scrollTop;
      const pushY = remaining < 32 ? remaining - 32 : 0;
      nextPinned = { machineId: id, pushY };
    }
  }
  return nextPinned;
}

function SidebarSearchRow({
  query,
  inputRef,
  onQueryChange,
  onSelectFirst,
  onClose,
}: {
  query: string;
  inputRef: React.RefObject<HTMLInputElement>;
  onQueryChange: (next: string) => void;
  onSelectFirst?: () => void;
  onClose: () => void;
}) {
  const { t } = useAdeI18n();
  return (
    <div className="ade-sidebar-search">
      <Search size={14} strokeWidth={1.8} style={{ color: 'var(--po-text-subtle)', flexShrink: 0 }} />
      <input
        ref={inputRef}
        type="text"
        value={query}
        placeholder={t('search')}
        className="ade-sidebar-search-input"
        onChange={e => onQueryChange(e.target.value)}
        onKeyDown={e => {
          if (isComposingKey(e)) return;
          if (e.key === 'Escape') {
            onClose();
          } else if (e.key === 'Enter' && onSelectFirst) {
            onSelectFirst();
            onClose();
          }
        }}
      />
      {query ? (
        <button
          type="button"
          className="ade-search-clear"
          aria-label={t('sb.clearSearch')}
          onClick={() => onQueryChange('')}
        >
          <X size={12} />
        </button>
      ) : (
        <span className="ade-kbd-hint">⌘K</span>
      )}
    </div>
  );
}

function useSessionSearch(target: ComputerTarget | null, singleComputer: boolean) {
  const { searchRequestTick, machines, machineRows, libraryState, openChatCard } = useAdeRuntime();
  const [query, setQuery] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const lastSearch = useRef(searchRequestTick);
  const closeSearch = useCallback(() => setQuery(null), []);
  const scopeKey = singleComputer ? target?.key : undefined;
  useEffect(closeSearch, [scopeKey, closeSearch]);
  const normalizedQuery = query?.trim().toLowerCase() ?? '';
  const offline = target?.offline;
  useEffect(() => {
    if (lastSearch.current === searchRequestTick) return;
    lastSearch.current = searchRequestTick;
    if (singleComputer && offline) return;
    setQuery('');
    const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [searchRequestTick, offline, singleComputer]);

  const firstMatch = useMemo(() => {
    if (!normalizedQuery) return;
    if (target?.kind === 'personal') {
      const { directory, select } = target.workspace;
      const row = directory?.sessions.find(item => item.title?.toLowerCase().includes(normalizedQuery));
      if (row) return () => select(row);
      if (singleComputer) return;
    }
    const scope = singleComputer && target?.kind === 'cloud' ? [target.machine] : machines;
    for (const machine of scope) {
      const spaces = libraryState.spaces.filter(space => space.projectId === machine.id);
      const card = libraryState.cards.find(item => item.projectId === machine.id && isCardListed(item)
        && cardMatchesQuery(item, spaces, normalizedQuery));
      if (card) return () => openChatCard(card.id);
    }
  }, [target, normalizedQuery, singleComputer, machines, libraryState.spaces, libraryState.cards, openChatCard]);

  const hasAnySearchMatch = !normalizedQuery || !!firstMatch ||
    machineRows.some(row => row.kind === 'personal' && row.computer.name.toLowerCase().includes(normalizedQuery)) ||
    libraryState.spaces.some(sp => sp.name.toLowerCase().includes(normalizedQuery));
  const searchRow = query !== null && <SidebarSearchRow query={query} inputRef={inputRef}
    onQueryChange={setQuery} onSelectFirst={firstMatch} onClose={closeSearch} />;
  return { searchRow, closeSearch, normalizedQuery, hasAnySearchMatch };
}

function SidebarEmptyNotices({
  machinesCount,
  machinesLoading,
  machinesError,
  normalizedQuery,
  hasAnySearchMatch,
  onRetry,
  onNewMachine,
}: {
  machinesCount: number;
  machinesLoading: boolean;
  machinesError: string | null;
  normalizedQuery: string;
  hasAnySearchMatch: boolean;
  onRetry: () => void;
  onNewMachine: () => void;
}) {
  const { t } = useAdeI18n();
  const { personalComputersLoading, personalComputersFailed } = useAdeRuntime();
  if ((machinesLoading || personalComputersLoading) && machinesCount === 0) {
    return <AdeSidebarSkeleton />;
  }
  if (!machinesLoading && machinesError && machinesCount === 0) {
    return (
      <div className="ade-sidebar-empty">
        <span>{t('sb.loadFailed')}</span>
        <button type="button" className="ade-inline-link" onClick={onRetry}>
          {t('retry')}
        </button>
      </div>
    );
  }
  if (!machinesLoading && !machinesError && machinesCount === 0) {
    return (
      <div className="ade-sidebar-empty">
        {!personalComputersFailed && <span>{t('sb.noMachines')}</span>}
        <DeploymentFeature name="cloudComputers">
          <button type="button" className="ade-inline-link" onClick={onNewMachine}>
            {t('sb.newMachinePlus')}
          </button>
        </DeploymentFeature>
      </div>
    );
  }
  if (normalizedQuery && !hasAnySearchMatch) {
    return <div className="ade-sidebar-empty">{t('sb.noMatches')}</div>;
  }
  return null;
}

function SidebarOverlays({
  menu,
  customize,
  customizeTarget,
  shareTarget,
  deleteTarget,
  deleting,
  onCloseMenu,
  onStartRename,
  onOpenCustomize,
  onCloseCustomize,
  onRequestDeleteMachine,
  onRequestShare,
  onCancelShare,
  onConfirmShare,
  onCancelDelete,
  onConfirmDelete,
  addToChat,
  onAddToChat,
  onCloseAddToChat,
}: {
  menu: ContextMenuState;
  customize: { projectId: string; x: number; y: number } | null;
  customizeTarget: CloudMachineCatalogItem | null;
  shareTarget: ShareConfirmTarget | null;
  deleteTarget: CloudMachineCatalogItem | null;
  deleting: boolean;
  onCloseMenu: () => void;
  onStartRename: (id: string, draft: string) => void;
  onOpenCustomize: (projectId: string, x: number, y: number) => void;
  onCloseCustomize: () => void;
  onRequestDeleteMachine: (machine: CloudMachineCatalogItem) => void;
  onRequestShare: (target: ShareConfirmTarget) => void;
  onCancelShare: () => void;
  onConfirmShare: () => void;
  onCancelDelete: () => void;
  onConfirmDelete: () => Promise<void>;
  addToChat: AddToChatTarget | null;
  onAddToChat: (target: AddToChatTarget) => void;
  onCloseAddToChat: () => void;
}) {
  const { library, dark, getIdentity, machines } = useAdeRuntime();
  const chatMachine = addToChat ? machines.find(m => m.id === addToChat.projectId) : undefined;
  return (
    <>
      <SidebarContextMenu
        menu={menu}
        onClose={onCloseMenu}
        onStartRename={onStartRename}
        onOpenCustomize={onOpenCustomize}
        onRequestDeleteMachine={onRequestDeleteMachine}
        onRequestShare={onRequestShare}
        onAddToChat={onAddToChat}
      />

      {customize && customizeTarget && (
        <ComputerCustomizePopover
          projectId={customizeTarget.id}
          defaultName={customizeTarget.name}
          identity={getIdentity(customizeTarget.id)}
          dark={dark}
          anchor={{ x: customize.x, y: customize.y }}
          onChange={next => library.setIdentity(customizeTarget.id, next)}
          onClose={onCloseCustomize}
        />
      )}

      {shareTarget && (
        <SidebarShareConfirmModal
          target={shareTarget}
          onCancel={onCancelShare}
          onConfirm={onConfirmShare}
        />
      )}

      {deleteTarget && (
        <SidebarDeleteMachineModal
          target={deleteTarget}
          deleting={deleting}
          onCancel={onCancelDelete}
          onConfirm={onConfirmDelete}
        />
      )}

      {addToChat && (
        <AddToChatDialog
          target={addToChat}
          machineName={getIdentity(addToChat.projectId).name || chatMachine?.name || ''}
          onClose={onCloseAddToChat}
        />
      )}
    </>
  );
}

type SharedLayoutProps = React.ComponentProps<typeof SidebarSectionsLayout>;

/**
 * Default, Sections and Two-line: the list under the "New chat" row. With no
 * computer yet (or while they load) every layout shows its notices here.
 */
function SidebarScrollBody({
  scrollRef,
  leftSidebarLayout,
  pinnedHeader,
  pinnedMachine,
  normalizedQuery,
  hasAnySearchMatch,
  sharedLayoutProps,
  onScroll,
  onToggleFold,
  onOpenMenu,
}: {
  scrollRef: React.RefObject<HTMLDivElement>;
  leftSidebarLayout: ReturnType<typeof useWorkspacePreferences>['leftSidebarLayout'];
  pinnedHeader: { machineId: string; pushY: number } | null;
  pinnedMachine: CloudMachineCatalogItem | null;
  normalizedQuery: string;
  hasAnySearchMatch: boolean;
  sharedLayoutProps: Omit<SharedLayoutProps, 'twoLine'>;
  onScroll: () => void;
  onToggleFold: (projectId: string) => void;
  onOpenMenu: (menu: ContextMenuState) => void;
}) {
  const { t } = useAdeI18n();
  const {
    machineRows,
    machinesLoading,
    machinesError,
    refreshMachines,
    setNewMachineOpen,
  } = useAdeRuntime();
  const sections = leftSidebarLayout === 'machine_sections' || leftSidebarLayout === 'two_line';
  const tree = !sections;
  const showNewMachineRow = tree && machineRows.length > 0 && !normalizedQuery;

  return (
    <div className="ade-sidebar-scroll-host">
      {tree && pinnedMachine && pinnedHeader && (
        <div className="ade-sticky-overlay">
          <div style={{ transform: `translateY(${pinnedHeader.pushY}px)` }}>
            <SidebarMachineHeading
              machine={pinnedMachine}
              sticky
              onToggleFold={onToggleFold}
              onOpenMenu={onOpenMenu}
            />
          </div>
        </div>
      )}

      <SidebarScroll scrollRef={scrollRef} sections={sections} onScroll={tree ? onScroll : undefined}>
        <DirectoryRetry />
        <DirectoryNotice>
          <SidebarEmptyNotices
            machinesCount={machineRows.length}
            machinesLoading={machinesLoading}
            machinesError={machinesError}
            normalizedQuery={normalizedQuery}
            hasAnySearchMatch={hasAnySearchMatch}
            onRetry={() => void refreshMachines()}
            onNewMachine={() => setNewMachineOpen(true)}
          />
        </DirectoryNotice>

        {sections && machineRows.length > 0 && (
          <SidebarSectionsLayout
            {...sharedLayoutProps}
            twoLine={leftSidebarLayout === 'two_line'}
          />
        )}

        {tree &&
          machineRows.map((row, mIdx) => {
            if (row.kind === 'creation') return <CreatingMachineRow key={row.key} creating={row.creation} />;
            if (row.kind === 'personal') return <PersonalSection key={row.key} computer={row.computer} options={sharedLayoutProps} />;
            return (
              <SidebarMachineGroup
                key={row.key}
                machine={row.machine}
                isFirst={mIdx === 0}
                layoutMode="default"
                {...sharedLayoutProps}
              />
            );
          })}

        {showNewMachineRow && (
          <DeploymentFeature name="cloudComputers">
            <button
              type="button"
              className="ade-sidebar-new-machine-row"
              onClick={() => setNewMachineOpen(true)}
            >
              <Plus size={14} strokeWidth={1.8} />
              <span>{t('newCloudMachine')}</span>
            </button>
          </DeploymentFeature>
        )}
      </SidebarScroll>
    </div>
  );
}

/** Home (All computers) navigation row for Default, Sections and Two-line layouts. */
function HomeNavRow() {
  const { t } = useAdeI18n();
  const { homeState, goHome } = useAdeRuntime();
  if (!overviewEnabled) return null;
  const isHome = homeState.view === 'home';
  return (
    <div className="ade-home-nav-wrap">
      <button
        type="button"
        className="ade-home-nav-btn"
        data-home-nav="true"
        data-selected={isHome ? 'true' : 'false'}
        aria-current={isHome ? 'page' : undefined}
        onClick={goHome}
      >
        <span className="ade-machine-mark-box">
          <LayoutGrid size={15} strokeWidth={1.8} />
        </span>
        <span className="ade-home-nav-label">{t('home.title')}</span>
      </button>
    </div>
  );
}

/** Rust `render_new_chat_row`: the Default, Sections and Two-line layouts only. */
function NewChatRow({ onNewChat }: { onNewChat: () => void }) {
  const { t } = useAdeI18n();
  return (
    <div className="ade-new-chat-wrap">
      <button type="button" className="ade-new-chat-btn" onClick={onNewChat}>
        <span className="ade-machine-mark-box">
          <SquarePen size={16} strokeWidth={1.8} />
        </span>
        <span className="ade-new-chat-label">{t('newChat')}</span>
        <span className="ade-new-chat-kbd">{newChatShortcut()}</span>
      </button>
    </div>
  );
}

function useSidebarControls(layout: ReturnType<typeof computerLayout>) {
  const { library } = useAdeRuntime();
  const controls = <SidebarTopBar onCollapse={() => library.setSidebarCollapsed(true)} />;
  return layout === 'computer_grid' ? { inline: controls } : { above: controls };
}

export function AgentSidebar({ target }: { target: ComputerTarget | null }) {
  const { t } = useAdeI18n();
  const {
    library,
    pool,
    machines,
    machineRows,
    libraryState, homeState,
    deleteCloudMachine,
    pushNotice,
  } = useAdeRuntime();
  const { unavailableCloud = [] } = usePersonal();
  const personal = target?.kind === 'personal';
  const { leftSidebarCardMark, leftSidebarLayout } = useWorkspacePreferences();

  const chosenLayout = computerLayout(leftSidebarLayout, machineRows.length + unavailableCloud.length);
  const { normalizedQuery, closeSearch, searchRow, hasAnySearchMatch } = useSessionSearch(target, !!chosenLayout);
  const [menu, setMenu] = useState<ContextMenuState>(null);
  const openMenu = useCallback((next: ContextMenuState) => setMenu(current => toggleMenu(current, next)), []);
  const [accountMenuOpen, setAccountMenuOpen] = useState(false);
  const [customize, setCustomize] = useState<{ projectId: string; x: number; y: number } | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [deleteTarget, setDeleteTarget] = useState<CloudMachineCatalogItem | null>(null);
  const [shareTarget, setShareTarget] = useState<ShareConfirmTarget | null>(null);
  const [addToChat, setAddToChat] = useState<AddToChatTarget | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [dragCardId, setDragCardId] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<{
    cardId: string;
    position: CardDropPosition;
  } | null>(null);
  const [pinnedHeader, setPinnedHeader] = useState<{ machineId: string; pushY: number } | null>(
    null,
  );
  const scrollRef = useRef<HTMLDivElement>(null);
  const scrollRafRef = useRef<number>(0);

  const dismissTopLayer = useCallback(() => {
    if (menu || accountMenuOpen) {
      setMenu(null);
      setAccountMenuOpen(false);
    } else if (shareTarget) {
      setShareTarget(null);
    } else if (deleteTarget && !deleting) {
      setDeleteTarget(null);
    } else {
      closeSearch();
    }
  }, [accountMenuOpen, closeSearch, deleteTarget, deleting, menu, shareTarget]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !isComposingKey(event)) dismissTopLayer();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [dismissTopLayer]);

  const handleScroll = useCallback(() => {
    if (scrollRafRef.current) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = 0;
      const el = scrollRef.current;
      if (!el) return;
      const next = computePinnedMachineHeader(el);
      setPinnedHeader(prev =>
        prev?.machineId === next?.machineId && prev?.pushY === next?.pushY ? prev : next,
      );
    });
  }, []);

  useEffect(() => {
    return () => {
      if (scrollRafRef.current) window.cancelAnimationFrame(scrollRafRef.current);
    };
  }, []);

  const handleNewChat = useNewChat();

  const handleToggleMachine = useCallback(
    (projectId: string) => {
      // Unfolding shows the group, which loads its chats (useMachineChats).
      library.setMachineFolded(projectId, !library.isMachineFolded(projectId));
    },
    [library],
  );

  const handleCardDrop = useCallback(
    (targetCard: AdeCard, event: React.DragEvent) => {
      event.preventDefault();
      setDropTarget(null);
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      const relY = (event.clientY - rect.top) / Math.max(1, rect.height);
      const pane = parsePaneDragPayload(event);
      if (pane) {
        if (pane.cardId && pane.cardId !== targetCard.id) {
          if (relY >= 0.25 && relY <= 0.75) {
            library.combinePaneIntoCard(pane.cardId, pane.sessionId, targetCard.id);
          } else {
            library.extractPaneToCard(
              pane.cardId,
              pane.sessionId,
              targetCard.spaceId,
              targetCard.id,
              relY > 0.75,
            );
          }
        }
        return;
      }
      if (!dragCardId || dragCardId === targetCard.id) return;
      library.moveCardToSpace(dragCardId, targetCard.spaceId, targetCard.id, relY >= 0.5);
      setDragCardId(null);
    },
    [dragCardId, library],
  );

  const pinnedMachine = useMemo(
    () => (pinnedHeader ? machines.find(m => m.id === pinnedHeader.machineId) ?? null : null),
    [machines, pinnedHeader],
  );
  const customizeTarget = customize ? machines.find(m => m.id === customize.projectId) ?? null : null;

  const cloudCard = homeState.view === 'home' ? homeState.chat?.cardId : libraryState.active.cardId;
  const sharedLayoutProps = {
    selectedCloudCardId: personal ? null : cloudCard,
    target, closeSearch, normalizedQuery,
    cardMarkStyle: leftSidebarCardMark,
    openMenu: menu,
    renamingId,
    renameDraft,
    dragCardId,
    dropTarget,
    onToggleFold: handleToggleMachine,
    onSetRenamingId: setRenamingId,
    onSetRenameDraft: setRenameDraft,
    onSetDragCardId: setDragCardId,
    onSetDropTarget: setDropTarget,
    onCardDrop: handleCardDrop,
    onOpenMenu: openMenu,
  };

  const controls = useSidebarControls(chosenLayout);

  return (
    <aside className="ade-sidebar" data-layout={leftSidebarLayout} aria-label={t('sb.label')}>
      {controls.above}

      {!personal && <HistoryStatus />}

      {chosenLayout && <DirectoryNotice />}
      {chosenLayout && <DirectoryRetry />}
      {chosenLayout === 'computer_grid' && (
        <SidebarComputerGridLayout
          {...sharedLayoutProps}
          controls={controls.inline}
          search={searchRow}
          scrollRef={scrollRef}
        />
      )}

      {chosenLayout === 'computer_rail' && (
        <SidebarComputerRailLayout
          {...sharedLayoutProps}
          search={searchRow}
          scrollRef={scrollRef}
        />
      )}

      {chosenLayout === null && (
        <>
          <HomeNavRow />
          {(personal || machines.length > 0) && <NewChatRow onNewChat={handleNewChat} />}
          {searchRow}
          <SidebarScrollBody
            scrollRef={scrollRef}
            leftSidebarLayout={leftSidebarLayout}
            pinnedHeader={pinnedHeader}
            pinnedMachine={pinnedMachine}
            normalizedQuery={normalizedQuery}
            hasAnySearchMatch={hasAnySearchMatch}
            sharedLayoutProps={sharedLayoutProps}
            onScroll={handleScroll}
            onToggleFold={handleToggleMachine}
            onOpenMenu={openMenu}
          />
        </>
      )}

      <SidebarAccountFooter
        accountMenuOpen={accountMenuOpen}
        onToggleMenu={() => setAccountMenuOpen(open => !open)}
        onCloseMenu={() => setAccountMenuOpen(false)}
      />

      <SidebarOverlays
        menu={menu}
        customize={customize}
        customizeTarget={customizeTarget}
        shareTarget={shareTarget}
        deleteTarget={deleteTarget}
        deleting={deleting}
        onCloseMenu={() => setMenu(null)}
        onStartRename={(id, draft) => {
          setRenamingId(id);
          setRenameDraft(draft);
        }}
        onOpenCustomize={(projectId, x, y) => setCustomize({ projectId, x, y })}
        onCloseCustomize={() => setCustomize(null)}
        onRequestDeleteMachine={setDeleteTarget}
        onRequestShare={setShareTarget}
        onCancelShare={() => setShareTarget(null)}
        onConfirmShare={() => {
          if (!shareTarget) return;
          void pool.updateVisibility(
            shareTarget.sessionLocalId,
            shareTarget.projectId,
            shareTarget.remoteSessionId,
            'project',
          );
          setShareTarget(null);
        }}
        addToChat={addToChat}
        onAddToChat={setAddToChat}
        onCloseAddToChat={() => setAddToChat(null)}
        onCancelDelete={() => setDeleteTarget(null)}
        onConfirmDelete={async () => {
          if (!deleteTarget) return;
          setDeleting(true);
          try {
            await deleteCloudMachine(deleteTarget.id);
            setDeleteTarget(null);
          } catch (error) {
            pushNotice(error instanceof Error ? error.message : t('dr.deleteMachineFailed'), 'error');
          } finally {
            setDeleting(false);
          }
        }}
      />

      <span className="sr-only" data-active-machine={target?.kind === 'cloud' ? target.machine.id : ''} />
    </aside>
  );
}

function computerLayout(value: ReturnType<typeof useWorkspacePreferences>['leftSidebarLayout'], count: number) {
  if (!count) return null;
  if (value === 'computer_grid' || value === 'computer_rail') return value;
  return null;
}
