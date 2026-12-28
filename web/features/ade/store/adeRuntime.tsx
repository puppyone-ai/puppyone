'use client';

import { useDeployment } from '@/contexts/Deployment';
import { overviewEnabled } from './overview';
import type { WorkspaceLocation } from '@/contexts/workspace/navigation/routes';

import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import { useTheme } from 'next-themes';
import { ByoStore, ByoStoreContext } from '../byo/byoStore';
import { useComputerCatalog } from './useComputerCatalog';
import type { MachineRow } from './machineCatalog';
import { useComputerDeletion } from './useComputerDeletion';
import { MachineCreationController, type MachineCreateInput } from './machineCreation';
import type { AdeHomeStore, AdeWorkspaceView, HomeDetailSurface, HomePresentationState } from './homeStore';
import {
  computeMachineSummary,
  deriveSessionStatus,
  projectMachineActivities,
  type MachineActivityItem,
} from './machineActivity';
import type { AdeScreenRuntime, ScreenRuntimeSnapshot } from '@/client/application/screen/screenRuntime';
import { useScopedAdeStores } from './useScopedAdeStores';
import { useAdeNavigation } from './useAdeNavigation';
import { useAuth } from '@/contexts/AccountProvider';
import { useOrganization } from '@/contexts/OrganizationContext';
import { useCloudAppearanceSync } from './appearanceSync';
import type { OrgMember, OrganizationInfo } from '@/client/application/projects/organizations';
import type { AdeLibraryStore, AdeLibraryState } from './libraryStore';
import type { AdeMachinePool, MachinePoolSnapshot } from './machinePool';
import type {
  AdeCard,
  AdeCreatingMachine,
  AdeNotice,
  CloudMachineCatalogItem,
  ComputerIdentity,
  MachinePresence,
  MachineSummary,
  RightDrawerSurface,
  SidebarStatusPriority,
  WorkbenchMemberPresence,
} from '../types';
import { adeT } from '../i18n';

export interface SpaceAccessInfo {
  orgId: string | null;
  spaceName: string | null;
  /** `true` if verified space owner, `false` if verified non-owner, `null` if unknown. */
  isSpaceOwner: boolean | null;
}

export interface AdeRuntimeContextValue {
  library: AdeLibraryStore;
  libraryState: AdeLibraryState;
  pool: AdeMachinePool;
  poolState: MachinePoolSnapshot;
  home: AdeHomeStore;
  homeState: HomePresentationState;
  screen: AdeScreenRuntime;
  screenState: ScreenRuntimeSnapshot;
  dark: boolean;
  userId: string | null;
  userEmail: string | null;
  userName: string | null;
  userAvatarUrl: string | null;
  signOut: () => Promise<void>;
  orgs: OrganizationInfo[];
  currentOrg: OrganizationInfo | null;
  switchOrg: (orgId: string) => void;
  refreshOrgs: () => Promise<void>;
  /** Entry targets only. Render the full list from machineRows. */
  machines: CloudMachineCatalogItem[];
  machineRows: MachineRow[];
  personalComputersFailed: boolean;
  personalComputersLoading: boolean;
  machinesLoading: boolean;
  catalogSettled: boolean;
  discoveryFailed: boolean;
  machinesError: string | null;
  refreshMachines: () => Promise<void>;
  refreshCloudPermissions: () => Promise<void>;
  activeMachine: CloudMachineCatalogItem | null;
  activeCard: AdeCard | null;
  getIdentity: (projectId: string) => ComputerIdentity;
  getMachineSummary: (projectId: string) => MachineSummary;
  getMachineActivities: (
    projectId: string,
    options?: { narrow?: boolean },
  ) => {
    activities: MachineActivityItem[];
    allActivities: MachineActivityItem[];
    latestActivityAt: number | null;
    hasWaiting: boolean;
  };
  getSessionStatus: (localSessionId: string) => SidebarStatusPriority | null;
  getPresence: (projectId: string) => MachinePresence;
  getSpaceAccess: (projectId: string) => SpaceAccessInfo;
  goHome: () => boolean;
  enterComputer: (
    projectId: string,
    opts?: { sessionId?: string | null; openSurface?: RightDrawerSurface; settingsSubview?: AdeLibraryState['drawer']['settingsSubview'] },
  ) => void;
  openChatCard: (cardId: string, focusedSessionId?: string) => void;
  openNewChat: (explicitProjectId?: string | null, spaceId?: string | null) => AdeCard | undefined;
  moveDraft: (cardId: string, sessionId: string, projectId: string) => boolean;
  openChatResource: (resource: HomeDetailSurface) => void;
  retryRouteSession: () => void;
  newChatPickerOpen: boolean;
  setNewChatPickerOpen: (open: boolean) => void;
  newMachineOpen: boolean;
  setNewMachineOpen: (open: boolean) => void;
  creatingMachine: AdeCreatingMachine | null;
  createMachine: (input: MachineCreateInput) => void;
  retryMachineCreation: () => void;
  dismissMachineError: () => void;
  notices: AdeNotice[];
  pushNotice: (message: string, tone?: AdeNotice['tone']) => void;
  dismissNotice: (id: string) => void;
  searchRequestTick: number;
  requestSidebarSearch: () => void;
  settingsTab: 'account' | 'appearance' | 'integrations' | 'experimental' | 'about' | null;
  openSettings: (tab?: 'account' | 'appearance' | 'integrations' | 'experimental' | 'about') => void;
  closeSettings: () => void;
  requestComputerDeletion: (machine: CloudMachineCatalogItem | null) => void;
  deleteTarget: CloudMachineCatalogItem | null;
  confirmComputerDeletion: () => Promise<void>;
}

const AdeRuntimeContext = createContext<AdeRuntimeContextValue | null>(null);

function extractUserProfile(session: ReturnType<typeof useAuth>['session']) {
  const meta = session?.user?.user_metadata as Record<string, unknown> | undefined;
  const userEmail = session?.user?.email ?? null;
  const userName =
    (meta?.full_name as string) ||
    (meta?.name as string) ||
    userEmail?.split('@')[0] ||
    null;
  const userAvatarUrl =
    (meta?.avatar_url as string) ||
    (meta?.picture as string) ||
    (meta?.avatarUrl as string) ||
    null;
  return { userEmail, userName, userAvatarUrl };
}

function buildFallbackPresence(params: {
  userId: string | null;
  userEmail: string | null;
  userName: string | null;
  userAvatarUrl: string | null;
  orgMembers: readonly OrgMember[] | undefined;
  working: boolean;
}): MachinePresence {
  const { userId, userEmail, userName, userAvatarUrl, orgMembers, working } = params;
  const members: WorkbenchMemberPresence[] = [];
  if (userId) {
    members.push({
      user_id: userId,
      display_name: userName,
      email: userEmail,
      avatar_url: userAvatarUrl,
      here: true,
      working,
    });
  }
  if (orgMembers) {
    for (const m of orgMembers) {
      if (m.user_id === userId) continue;
      members.push({
        user_id: m.user_id,
        display_name: m.display_name,
        email: m.email,
        avatar_url: m.avatar_url,
        here: false,
        working: false,
      });
    }
  }
  return {
    members,
    starMembers: members.map(m => ({ id: m.user_id, here: m.here, working: m.working })),
    activityBuckets: [],
    activeRuns: working ? 1 : 0,
  };
}

function usePresenceHeartbeat(args: {
  signedIn: boolean;
  activeProjectId: string | null;
  activeComputeStatus: string;
  previewPath: string | null;
  pool: AdeMachinePool;
}) {
  const { signedIn, activeProjectId, activeComputeStatus, previewPath, pool } = args;
  const previewPathRef = useRef<string | null>(previewPath);
  previewPathRef.current = previewPath;
  useEffect(() => {
    if (!signedIn || !activeProjectId || activeComputeStatus !== 'live') return;
    void pool.heartbeatPresence(activeProjectId, previewPathRef.current, false);
    const interval = window.setInterval(() => {
      if (document.visibilityState === 'hidden') return;
      void pool.heartbeatPresence(activeProjectId, previewPathRef.current, false);
    }, 15_000);
    return () => {
      window.clearInterval(interval);
      void pool.heartbeatPresence(activeProjectId, null, true);
    };
  }, [activeComputeStatus, activeProjectId, signedIn, pool, previewPath]);
}

function useRecoveryLifecycle(args: {
  signedIn: boolean;
  activeProjectId: string | null;
  pool: AdeMachinePool;
  pushNotice: (msg: string, tone?: AdeNotice['tone']) => void;
}) {
  const { signedIn, activeProjectId, pool, pushNotice } = args;
  const hiddenAtRef = useRef<number>(0);

  useEffect(() => {
    if (!signedIn || !activeProjectId) return;
    const onOffline = () => pushNotice(adeT('shell.offline'), 'warning');
    const onOnline = () => {
      pushNotice(adeT('shell.backOnline'), 'info');
      void pool.peekWorkbench(activeProjectId);
      void pool.syncMachineSessions(activeProjectId, true);
    };
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') {
        hiddenAtRef.current = Date.now();
      } else if (hiddenAtRef.current > 0 && Date.now() - hiddenAtRef.current > 5_000) {
        hiddenAtRef.current = 0;
        void pool.peekWorkbench(activeProjectId);
        void pool.syncMachineSessions(activeProjectId, true);
      }
    };
    window.addEventListener('offline', onOffline);
    window.addEventListener('online', onOnline);
    document.addEventListener('visibilitychange', onVisibility);
    // Slack questions arrive without any local action. Poll only the visible
    // computer's read-only catalog; never issue a wake or a send here.
    const timer = window.setInterval(() => {
      if (!document.hidden && navigator.onLine) void pool.syncMachineSessions(activeProjectId, true);
    }, 60_000);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('offline', onOffline);
      window.removeEventListener('online', onOnline);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [activeProjectId, signedIn, pool, pushNotice]);
}

// Bootstrap even cold catalogs. Keep only four list jobs outstanding so a
// foreground selection does not queue behind dozens of unseen computers.
function useHomeDiscovery(pool: AdeMachinePool, machines: CloudMachineCatalogItem[], enabled: boolean) {
  const catalog = enabled ? JSON.stringify(machines.map(m => m.id)) : '';
  useEffect(() => {
    if (!catalog) return;
    const ids: string[] = JSON.parse(catalog);
    let cancelled = false;
    let index = 0;
    const readNext = async () => {
      while (!cancelled && index < ids.length) {
        const projectId = ids[index++]!;
        if (!pool.getSnapshot().sessionsLoaded[projectId]) await pool.syncMachineSessions(projectId);
      }
    };
    for (let worker = 0; worker < Math.min(4, ids.length); worker++) void readNext();
    return () => { cancelled = true; };
  }, [catalog, pool]);
}

function resolveVisiblePreviewPath(
  activeProjectId: string | null,
  homeState: HomePresentationState,
  drawer: AdeLibraryState['drawer'],
): string | null {
  if (!activeProjectId) return null;
  if (homeState.view === 'home') {
    return homeState.detail?.kind === 'preview' && homeState.detail.projectId === activeProjectId
      ? homeState.detail.target.path
      : null;
  }
  if (drawer.open && drawer.surface === 'preview') {
    return drawer.preview?.projectId === activeProjectId ? drawer.preview.path : null;
  }
  return null;
}

export function resolveSpaceAccess(
  projectId: string,
  machines: readonly CloudMachineCatalogItem[],
  orgs: readonly OrganizationInfo[],
  orgMembersCache: Readonly<Record<string, OrgMember[]>>,
  userId: string | null,
): SpaceAccessInfo {
  const machine = machines.find(m => m.id === projectId);
  if (!machine) return { orgId: null, spaceName: null, isSpaceOwner: null };
  const org = orgs.find(o => o.id === machine.orgId) ?? null;
  // Managing one computer never confers ownership of the subscription.
  if (!org || !userId) return { orgId: null, spaceName: null, isSpaceOwner: null };
  const members = machine.orgId ? orgMembersCache[machine.orgId] : undefined;
  const me = members && userId ? members.find(m => m.user_id === userId) : undefined;
  const role = org.role || me?.role;
  return {
    orgId: machine.orgId || null,
    spaceName: org?.name ?? null,
    isSpaceOwner: role ? role === 'owner' : null,
  };
}

function useAdeNotices() {
  const [notices, setNotices] = useState<AdeNotice[]>([]);
  const pushNotice = useCallback((message: string, tone: AdeNotice['tone'] = 'info') => {
    const id = `notice_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    setNotices(prev => [...prev.slice(-3), { id, message, tone, createdAt: Date.now() }]);
    window.setTimeout(() => {
      setNotices(prev => prev.filter(n => n.id !== id));
    }, 5_000);
  }, []);

  const dismissNotice = useCallback((id: string) => {
    setNotices(prev => prev.filter(n => n.id !== id));
  }, []);

  return { notices, pushNotice, dismissNotice };
}

function useActiveComputer({
  signedIn, libraryState, homeState, pool, poolState, machines, visibleIds, orgId, pushNotice,
}: {
  signedIn: boolean;
  libraryState: AdeLibraryState;
  homeState: HomePresentationState;
  pool: AdeMachinePool;
  poolState: MachinePoolSnapshot;
  machines: CloudMachineCatalogItem[];
  visibleIds: ReadonlySet<string>;
  orgId: string | null;
  pushNotice: AdeRuntimeContextValue['pushNotice'];
}) {
  // Determine the active chat context strictly without falling back to machines[0] in Home.
  const activeProjectId = useMemo(() => {
    if (homeState.view !== 'home' && homeState.routeError) return null;
    const id = homeState.view === 'home' ? homeState.chat?.projectId : libraryState.active.projectId;
    return id && visibleIds.has(id) ? id : null;
  }, [homeState.chat?.projectId, homeState.routeError, homeState.view, libraryState.active.projectId, visibleIds]);

  useEffect(() => {
    if (!signedIn || !activeProjectId) return;
    void pool.syncMachineSessions(activeProjectId);
    // Only peek workbench passively when in single-computer mode (or when active chat exists);
    // Home pure grid never pokes workbench automatically (S01 / P01).
    if (homeState.view === 'computer') {
      void pool.peekWorkbench(activeProjectId);
    }
  }, [activeProjectId, signedIn, homeState.view, pool]);

  const activeMachine = useMemo(
    () => (activeProjectId ? machines.find(m => m.id === activeProjectId) ?? null : null),
    [activeProjectId, machines],
  );
  const focusedScreenMachine = useMemo(
    () => (homeState.focusedProjectId ? machines.find(m => m.id === homeState.focusedProjectId) ?? null : null),
    [homeState.focusedProjectId, machines],
  );
  // Reuse the account + organization keyed directory used by member settings.
  const includeMembers = Boolean(signedIn && (activeMachine?.isTeamSpace || focusedScreenMachine?.isTeamSpace));
  const { members } = useOrganization({ includeMembers });
  const orgMembersCache = useMemo<Record<string, OrgMember[]>>(
    () => includeMembers && orgId && members ? { [orgId]: members } : {},
    [includeMembers, members, orgId],
  );
  const visiblePreviewPath = useMemo(
    () => resolveVisiblePreviewPath(activeProjectId, homeState, libraryState.drawer),
    [activeProjectId, homeState, libraryState.drawer],
  );

  const activeComputeStatus = activeProjectId
    ? poolState.compute[activeProjectId]?.status ?? 'cold'
    : 'cold';
  usePresenceHeartbeat({
    signedIn,
    activeProjectId,
    activeComputeStatus,
    previewPath: visiblePreviewPath,
    pool,
  });
  useRecoveryLifecycle({ signedIn, activeProjectId, pool, pushNotice });
  return { activeMachine, orgMembersCache };
}

export function AdeRuntimeProvider({
  initialView,
  initialProjectId,
  initialLocation,
  initialSessionId,
  children,
}: {
  initialView?: AdeWorkspaceView;
  initialProjectId?: string | null;
  initialLocation?: WorkspaceLocation | null;
  initialSessionId?: string | null;
  children: ReactNode;
}) {
  const { cloudComputers } = useDeployment();
  const resolvedInitialView: AdeWorkspaceView = initialView ?? (initialProjectId ? 'computer' : 'home');
  const { session, userId, isAuthReady, signOut } = useAuth();
  const organization = useOrganization();
  const { orgs, currentOrg, switchOrg, refreshOrgs } = organization;
  const { resolvedTheme } = useTheme();
  const dark = resolvedTheme === 'dark';

  // Scope stores by userId only so switching orgs/machines never wipes open streams/splits.
  const { library, pool, creations, home, screen } = useScopedAdeStores(userId, resolvedInitialView);
  const orgId = currentOrg?.id ?? null;
  // Retain per-org operations (including retry checkpoints) while the shared
  // pool keeps the account's existing terminals and conversations alive.
  const creation = useMemo(() => {
    const existing = creations.get(orgId);
    if (existing) return existing;
    const controller = new MachineCreationController(library, pool);
    creations.set(orgId, controller);
    return controller;
  }, [creations, library, orgId, pool]);
  const catalog = useMemo(() => new ByoStore(project => pool.ensureAgentCompute(project)), [pool]);

  const accountLibrary = useSyncExternalStore(library.subscribe, library.getSnapshot, library.getSnapshot);
  const poolState = useSyncExternalStore(pool.subscribe, pool.getSnapshot, pool.getSnapshot);
  const homeState = useSyncExternalStore(home.subscribe, home.getSnapshot, home.getSnapshot);
  const screenState = useSyncExternalStore(screen.subscribe, screen.getSnapshot, screen.getSnapshot);

  const { newMachineOpen, creatingMachine } = useSyncExternalStore(
    creation.subscribe, creation.getSnapshot, creation.getSnapshot,
  );
  const setNewMachineOpen = useCallback((open: boolean) => {
    if (!open || cloudComputers) creation.setOpen(open);
  }, [cloudComputers, creation]);
  const { notices, pushNotice, dismissNotice } = useAdeNotices();
  const [searchRequestTick, setSearchRequestTick] = useState(0);
  const [newChatPickerOpen, setNewChatPickerOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<
    'account' | 'appearance' | 'integrations' | 'experimental' | 'about' | null
  >(null);

  const requestSidebarSearch = useCallback(() => {
    library.setSidebarCollapsed(false);
    setSearchRequestTick(t => t + 1);
  }, [library]);

  const {
    machines, machineRows, projects, personalComputersFailed, personalLoading,
    discoveryFailed, catalogSettled, loading, machinesError, publishProject, refreshMachines, refreshCloudPermissions,
  } = useComputerCatalog(session ? userId : null, organization, poolState, creatingMachine);
  useCloudAppearanceSync(library, projects);
  const visibleIds = useMemo(() => new Set(machines.map(m => m.id)), [machines]);
  const libraryState = useMemo(() => ({
    ...accountLibrary,
    cards: accountLibrary.cards.filter(card => visibleIds.has(card.projectId)),
  }), [accountLibrary, visibleIds]);
  const scope = useRef({ orgId, creation, home });
  useLayoutEffect(() => {
    const previous = scope.current;
    scope.current = { orgId, creation, home };
    if (previous.home === home && previous.orgId && previous.orgId !== orgId) {
      previous.creation.setOpen(false);
      setNewChatPickerOpen(false);
      screen.onReturnToGrid();
      home.reset();
    }
  }, [creation, home, orgId, screen]);
  useHomeDiscovery(pool, machines, Boolean(cloudComputers && overviewEnabled && userId && homeState.view === 'home'));

  const {
    goHome,
    enterCreatedComputer,
    enterComputer,
    openChatCard,
    openNewChat,
    moveDraft,
    openChatResource,
    retryRouteSession,
  } = useAdeNavigation({
    initialView: resolvedInitialView,
    initialLocation,
    initialProjectId,
    initialSessionId,
    isAuthReady,
    hasSession: Boolean(session),
    catalogSettled,
    machines,
    library,
    libraryState,
    pool,
    poolState,
    home,
    homeState,
    screen,
    setNewMachineOpen,
    setNewChatPickerOpen,
  });

  const createMachine = useCallback((input: MachineCreateInput) => {
    if (!cloudComputers || !currentOrg || scope.current.creation !== creation || currentOrg.id !== input.targetOrg.id
        || currentOrg.role === 'viewer' || currentOrg.can_create_projects === false) return;
    creation.start({ ...input, targetOrg: currentOrg }, projects, {
      publishProject,
      notifyReady: name => {
        if (scope.current.creation === creation) pushNotice(adeT('nm.ready', { name }), 'success');
      },
      onForegroundArrived: enterCreatedComputer,
    });
  }, [cloudComputers, creation, currentOrg, enterCreatedComputer, projects, publishProject, pushNotice]);

  // Reconcile the single screen runtime whenever pool compute/sandbox state changes.
  useEffect(() => {
    screen.reconcileTarget();
  }, [poolState.agentCompute, poolState.sandbox, screen]);

  const signedIn = Boolean(session && userId);

  const { activeMachine, orgMembersCache } = useActiveComputer({
    signedIn, libraryState, homeState, pool, poolState, machines, visibleIds, orgId, pushNotice,
  });

  useEffect(() => {
    if (!libraryState.arrivedMachineId) return;
    const timer = window.setTimeout(() => library.markArrivedMachine(null), 1600);
    return () => window.clearTimeout(timer);
  }, [library, libraryState.arrivedMachineId]);

  const activeCard = useMemo(() => {
    if (homeState.view === 'home') {
      const chatCardId = homeState.chat?.cardId;
      return chatCardId ? libraryState.cards.find(c => c.id === chatCardId) ?? null : null;
    }
    if (homeState.routeError) return null;
    return libraryState.cards.find(c => c.id === libraryState.active.cardId) ?? null;
  }, [homeState.chat?.cardId, homeState.routeError, homeState.view, libraryState.active.cardId, libraryState.cards]);

  const getIdentity = useCallback(
    (projectId: string) => library.resolveIdentity(projectId),
    [library],
  );
  const getSessionStatus = useCallback(
    (localSessionId: string) => {
      const sessionRef = libraryState.cards
        .flatMap(c => c.sessions)
        .find(s => s.id === localSessionId);
      return deriveSessionStatus(poolState.transcripts[localSessionId], sessionRef);
    },
    [libraryState.cards, poolState.transcripts],
  );
  const getMachineSummary = useCallback(
    (projectId: string) => computeMachineSummary(libraryState.cards, projectId, poolState.transcripts),
    [libraryState.cards, poolState.transcripts],
  );
  const getMachineActivities = useCallback(
    (projectId: string, options?: { narrow?: boolean }) =>
      projectMachineActivities(libraryState.cards, projectId, poolState.transcripts, options),
    [libraryState.cards, poolState.transcripts],
  );
  const getSpaceAccess = useCallback(
    (projectId: string) => resolveSpaceAccess(projectId, machines, orgs, orgMembersCache, userId),
    [machines, orgMembersCache, orgs, userId],
  );

  const { userEmail, userName, userAvatarUrl } = extractUserProfile(session);

  const getPresence = useCallback(
    (projectId: string) => {
      const live = poolState.presence[projectId];
      if (live && live.members.length > 0) return live;
      const machine = machines.find(m => m.id === projectId);
      const summary = computeMachineSummary(libraryState.cards, projectId, poolState.transcripts);
      return buildFallbackPresence({
        userId,
        userEmail,
        userName,
        userAvatarUrl,
        orgMembers: machine?.isTeamSpace ? orgMembersCache[machine.orgId] : undefined,
        working: summary.running > 0,
      });
    },
    [
      libraryState.cards,
      machines,
      orgMembersCache,
      poolState.presence,
      poolState.transcripts,
      userAvatarUrl,
      userEmail,
      userId,
      userName,
    ],
  );

  const machinesLoading = !isAuthReady || !session || loading;
  const onDeleted = useCallback((id: string) => {
    if (scope.current.home !== home || scope.current.orgId !== orgId) return;
    const leaving = home.getSnapshot().view === 'computer' && library.getSnapshot().active.projectId === id;
    library.removeMachine(id);
    if (leaving) goHome();
  }, [goHome, home, library, orgId]);
  const { requestComputerDeletion, deleteTarget, confirmComputerDeletion } = useComputerDeletion({
    userId, orgId, machines, machinesLoading, machinesError, discoveryFailed, onDeleted,
  });

  const value = useMemo<AdeRuntimeContextValue>(
    () => ({
      library,
      libraryState,
      pool,
      poolState,
      home,
      homeState,
      screen,
      screenState,
      dark,
      userId,
      userEmail,
      userName,
      userAvatarUrl,
      signOut,
      orgs,
      currentOrg,
      switchOrg,
      refreshOrgs,
      machines,
      machineRows,
      personalComputersFailed,
      personalComputersLoading: personalLoading,
      machinesLoading,
      discoveryFailed,
      catalogSettled: catalogSettled && !personalLoading,
      machinesError,
      refreshMachines,
      refreshCloudPermissions,
      activeMachine,
      activeCard,
      getIdentity,
      getMachineSummary,
      getMachineActivities,
      getSessionStatus,
      getPresence,
      getSpaceAccess,
      goHome,
      enterComputer,
      openChatCard,
      openNewChat,
      moveDraft,
      openChatResource,
      retryRouteSession,
      newChatPickerOpen,
      setNewChatPickerOpen,
      newMachineOpen: cloudComputers && newMachineOpen,
      setNewMachineOpen,
      creatingMachine,
      createMachine,
      retryMachineCreation: () => {
        if (cloudComputers && scope.current.creation === creation && currentOrg && currentOrg.role !== 'viewer'
            && currentOrg.can_create_projects !== false) creation.retry();
      },
      dismissMachineError: creation.dismissError,
      notices,
      pushNotice,
      dismissNotice,
      searchRequestTick,
      requestSidebarSearch,
      settingsTab,
      openSettings: (tab = 'account') => setSettingsTab(tab),
      closeSettings: () => setSettingsTab(null),
      requestComputerDeletion, deleteTarget, confirmComputerDeletion,
    }),
    [
      activeCard, activeMachine, catalogSettled, creatingMachine, currentOrg, dark, requestComputerDeletion, deleteTarget, confirmComputerDeletion,
      discoveryFailed, machinesLoading, machinesError,
      dismissNotice, enterComputer, getIdentity, getMachineActivities, getMachineSummary, getPresence,
      getSessionStatus, getSpaceAccess, goHome, home, homeState, library, libraryState,
      machines, machineRows, personalComputersFailed, personalLoading, newChatPickerOpen, newMachineOpen, cloudComputers, setNewMachineOpen, notices, openChatCard, openChatResource,
      moveDraft, openNewChat, orgs, pool, poolState,
      pushNotice, refreshMachines, refreshCloudPermissions, refreshOrgs, requestSidebarSearch, retryRouteSession, screen,
      screenState, creation, createMachine, searchRequestTick, settingsTab, signOut, switchOrg,
      userAvatarUrl, userEmail, userId, userName,
    ],
  );

  return <AdeRuntimeContext.Provider value={value}>
    <ByoStoreContext.Provider value={catalog}>{children}</ByoStoreContext.Provider>
  </AdeRuntimeContext.Provider>;
}

export function useSlackOrigin(projectId: string, sessionId?: string | null) {
  const runtime = useContext(AdeRuntimeContext);
  return sessionId ? runtime?.poolState.slackOrigins?.[projectId]?.get(sessionId) : undefined;
}

export function useAdeRuntime(): AdeRuntimeContextValue {
  const ctx = useContext(AdeRuntimeContext);
  if (!ctx) throw new Error('useAdeRuntime must be used inside AdeRuntimeProvider');
  return ctx;
}

/**
 * A computer's chat list loads when the sidebar shows it (an unfolded tree
 * group, a section, the chosen computer), not only for the active computer.
 * The read is control-plane only, so it never wakes the computer.
 */
export function useMachineChats(projectId: string, shown: boolean) {
  const { pool, userId } = useAdeRuntime();
  useEffect(() => {
    if (shown && userId) void pool.syncMachineSessions(projectId);
  }, [pool, projectId, shown, userId]);
}
