import { useWorkspaceEntryBootstrap } from "./features/app-shell/useWorkspaceEntryBootstrap";
import { useHeaderCoachmarks } from "./features/app-shell/headerCoachmarks";
import { useGitPresentation } from "./features/app-shell/useGitPresentation";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  closeDocumentWorkingCopy,
  withEditorDocumentOperations,
  closeDocumentWorkingCopiesUnderResource,
  createWorkspaceResourceUri,
  isDataResourceUri,
  isDocumentDataNode,
  qualifyDataResourcePath,
  type DataNode,
  type Workspace,
  type WorkspaceContentChange,
  type WorkspaceFolder,
} from "@puppyone/shared-ui";
import { useLocalization } from "@puppyone/localization";
import type { DesktopView } from "./components/ProjectShell";
import {
  isSettingsSectionAvailable,
  SettingsDialog,
  type SettingsSection,
} from "./features/settings";
import { useAccountCloudWorkspace } from "./features/cloud/workbench/useAccountCloudWorkspace";
import { HomepageComputers, useHomepageFolderSharing, useHostFolderPlace } from "./features/hosts";
import { ProjectFolderNotices, UnavailableProjectDialog, folderStatusCaption, useFolderAvailability, useFolderRelocation } from "./features/app-shell/folder-availability";
import { DeviceFolderWorkbenchSurface } from "./app/DeviceFolderWorkbenchSurface";
import { ProjectWindow } from "./app/ProjectWindow";
import { useProjectOpeningSurfaces } from "./app/useProjectOpeningSurfaces";
import { useWindowProjectNavigation, type ProjectDesktopView } from "./app/useWindowProjectNavigation";
import { CloudWorkspaceHeaderTools } from "./features/cloud/workbench/CloudWorkspaceHeaderTools";
import { CloudWorkspaceAgentMark, CloudWorkspaceAgentPeople } from "./app/CloudWorkspaceAgentPeople";
import { CloudWorkspaceMemberPeople } from "./app/CloudWorkspaceMemberPeople";
import { LiveryBanner, resolveLiveryAccent, resolveSpaceLivery } from "./features/cloud/livery";
import { useCloudWorkspacePresence } from "./features/cloud/workbench/useCloudWorkspacePresence";
import { useCloudAgentWorkspace } from "./features/cloud/agent/useCloudAgentWorkspace";
import { CloudWorkspaceSidebar } from "./features/cloud/workbench/CloudWorkspaceSidebar";
import { useCloudWorkspaceSidebar } from "./features/cloud/workbench/useCloudWorkspaceSidebar";
import { resolveSettingsSpace } from "./features/cloud/spaces/resolveSettingsSpace";
import { resolveProjectSpace, spaceDisplayName } from "./features/cloud/spaces/spacePresentation";
import { CreateTeamDialog } from "./features/settings/main/CreateTeamDialog";
import "./app/space-navigation.css";
import { WindowNavigationProvider, type WindowNavigation } from "./components/WindowNavigation";
import type { HomepagePlaceFocus } from "./components/onboarding/useProjectGroupFocus";
import { useCloudSpaces } from "./features/cloud/spaces/useCloudSpaces";
import { useCloudSpacePublishIntent, type CloudSpacePublishTarget } from "./features/cloud/spaces/useCloudSpacePublishIntent";
import { useHomepageCloudProjects } from "./features/cloud/workbench/useHomepageCloudProjects";
import { useCloudOrganizationName } from "./features/cloud/workbench/useCloudOrganizationName";
import { HomepageCloudStatus } from "./features/cloud/workbench/HomepageCloudStatus";
import { HeaderSignInButton } from "./features/cloud/workbench/CloudAccountButton";
import {
  AccountCloudWorkspaceSurface,
  useAccountCloudWorkspacePresentation,
} from "./app/AccountCloudWorkspaceSurface";
import { getCloudAuthSession, resolveCloudAuthState } from "./features/cloud/auth";
import { FirstRunSignInScreen } from "./features/cloud/auth/FirstRunSignInScreen";
import { useFirstRunSignIn } from "./features/cloud/auth/useFirstRunSignIn";
import { useNativeCloudWorkbench } from "./features/cloud/workbench/useNativeCloudWorkbench";
import {
  MinimalOnboarding,
} from "./components/MinimalOnboarding";
import {
  closeAgentChatWorkbenchItem,
  createAgentChatCloseAdapter,
  discardPreparedAgentChatWorkbenchItem,
  loadAgentChatHistoryBrowser,
  loadAgentChatWorkbenchItem,
  prepareAgentChatWorkbenchItem,
  resolveAgentWorkspaceProviderPath,
} from "./features/desktop-agent/lazy";
import {
  isDesktopTerminalEnabled,
} from "./features/desktop-terminal";
import { createTerminalWorkbenchContribution } from "./features/desktop-terminal/workbench/TerminalWorkbenchContribution";
import { readTerminalAppearance } from "./features/desktop-terminal/runtime/terminalAppearance";
import { AuxiliaryWorkbenchPanel } from "./features/app-shell/auxiliary-workbench/AuxiliaryWorkbenchPanel";
import { AuxiliaryWorkbenchLauncher } from "./features/app-shell/auxiliary-workbench/AuxiliaryWorkbenchLauncher";
import { ProjectSessionManager } from "./features/app-shell/project-sessions/ProjectSessionManager";
import { getProjectSessionClient } from "./features/app-shell/project-sessions/projectSessionClient";
import { useProjectSession } from "./features/app-shell/project-sessions/useProjectSession";
import { useDesktopUpdates } from "./features/updates";
import {
  readPuppyoneWorkspaceConfig,
  removeWorkspaceGitRemote,
  showHomepage,
} from "./lib/localFiles";
import {
  closeHostFolder,
  consumePendingAgentStart,
  setPendingAgentStart,
  showWindowProject,
  useWindowProject,
  windowProjectStore,
} from "./features/app-shell/window-project/windowProjectStore";
import { useHostFolderRestore } from "./features/app-shell/window-project/useHostFolderRestore";
import { normalizeCloudApiBaseUrl } from "../shared/cloudEndpoint.js";
import { ProjectNavigationFailure } from "./features/app-shell/ProjectNavigationFailure";
import {
  createCloudProject,
  getDesktopCloudApiBaseUrl,
  type DesktopCloudSession,
} from "./lib/cloudApi";
import { resolveVisibleCreateNewMenuItems } from "./preferences";
import type { GitRemoteSummary, PuppyoneWorkspaceConfig } from "./types/electron";
import {
  mergePuppyoneWorkspaceConfig,
} from "./features/app-shell/preferences";
import { DesktopTitlebarContext } from "./features/app-shell/DesktopTitlebarContext";
import { cloudProjectAddress, localProjectAddress, resolveProjectPlaceMenu } from "./features/app-shell/project-place/projectPlaceMenuState";
import { DesktopWorkspaceContent } from "./features/app-shell/DesktopWorkspaceContent";
import { DesktopWorkspaceLocationSurface } from "./features/app-shell/DesktopWorkspaceLocationSurface";
import { DesktopTitlebarActions } from "./features/app-shell/DesktopTitlebarActions";
import {
  DesktopShellLocationBar,
  resolveDesktopShellLocationPath,
  resolveDesktopShellWorkspaceEntryPath,
} from "./features/app-shell/DesktopShellLocationBar";
import { DesktopOverlayPortal } from "./components/DesktopOverlayPortal";
import { DesktopHelpLauncher } from "./features/app-shell/DesktopHelpLauncher";
import { useDesktopPlatformCapabilities } from "./platform/useDesktopPlatformCapabilities";
import { RestoringWorkspaceScreen } from "./features/app-shell/RestoringWorkspaceScreen";
import { useHomepageFirstPaint, useHomepageListHold } from "./features/app-shell/useHomepageFirstPaint";
import { useDesktopPreference, useDesktopAppearance, useDesktopPreferenceEffects } from "./features/settings";
import { useWorkspaceLifecycle } from "./features/app-shell/useWorkspaceLifecycle";
import { usePuppyoneConfig } from "./features/app-shell/usePuppyoneConfig";
import { useExternalFileOpen } from "./features/external-apps/useExternalFileOpen";
import { useDesktopCloudSession } from "./features/cloud/hooks/useDesktopCloudSession";
import {
  getResolvedCloudProjectId,
  useCurrentRepositoryCloudContext,
} from "./features/cloud/project/context";
import {
  localFolderCloudNoticeKey,
  resolveLocalFolderCloudEntry,
  resolveLocalFolderCloudNotice,
} from "./features/cloud/project/localFolderCloudNoticeState";
import { LocalFolderCloudNotice } from "./features/cloud/project/LocalFolderCloudNotice";
import {
  canDisconnectCloudLink,
  CloudLinkDisconnectDialog,
} from "./features/cloud/project/CloudLinkDisconnectDialog";
import { useAccountAvailable, useCloudEnabled, useHostDevicesEnabled } from "./features/flags";
import { usePaymentsExperience } from "./features/payments/usePaymentsExperience";
import {
  DesktopCreateEntryMenu,
  DesktopNodeActionMenu,
} from "./features/data-workspace/nodeActions";
import { createExplorerDataPort } from "./features/data-workspace/explorer";
import { createWorkbenchDataService } from "./features/data-workspace/workbenchDataPort";
import { useProjectExplorerSelection } from "./features/data-workspace/useProjectExplorerSession";
import { explorerPinsStore, getExplorerPinsProjectKey } from "./features/data-workspace/explorerPins";
import { useDataNodeActions } from "./features/data-workspace/useDataNodeActions";
import { EditorHeaderTabs } from "./features/editor-workbench/header/EditorHeaderTabs";
import { useAiEditReviewRequest } from "./features/data-workspace/useAiEditReviewRequest";
import { useWorkbenchWorkspaceContentWatch } from "./features/data-workspace/useWorkbenchWorkspaceContentWatch";
import { appendWorkbenchResourceContentChange, appendWorkbenchWorkspaceContentChange } from "./features/data-workspace/workbenchWorkspaceContentChange";
import {
  BranchSwitchConflictDialog,
  GitOperationErrorDialog,
} from "./features/source-control/operationDialogs";
import { useDesktopGitController } from "./features/source-control/useDesktopGitController";
import { GitChangesSidebar } from "./features/source-control/GitChangesSidebar";
import { GitHistorySidebar } from "./features/source-control/GitHistorySidebar";
import { createRepositoryRefreshReason } from "./features/source-control/repositoryRefreshPolicy";
import { getGitTitlebarStatus } from "./features/source-control/gitTitlebarStatus";
import { shouldBlockWorkspaceCloudResolution } from "./features/cloud/workspace/workspaceCloudResolutionKey";
import { useCloudInitialization } from "./features/cloud/initialization/useCloudInitialization";
import { CloudPublishHeaderStatus } from "./features/cloud/initialization/CloudPublishHeaderStatus";
import { useCloudPublishHeaderStatus } from "./features/cloud/initialization/useCloudPublishHeaderStatus";
import { isCleanupRequested, resolvePausedStage } from "./features/cloud/initialization/CloudPublishResume";
import { useProjectReachExperience } from "./features/project-reach";
import { reachHeaderChangesStatus } from "./features/source-control/reach/reachHeaderChangesStatus";
import {
  TYPOGRAPHY_SCALE_METRICS,
  useTypographyCatalog,
  useTypographyRuntime,
} from "./features/typography";
import {
  resolveSurfaceAppearance,
  SurfaceAppearanceProvider,
} from "./features/appearance/AppearanceRuntime";
import { useDesktopEditorWorkbench } from "./features/editor-workbench/controller/useDesktopEditorWorkbench";
import type {
  AuxiliaryWorkbenchContribution,
  AuxiliaryWorkbenchHistoryBrowserContext,
} from "./lib/workbench/types";
import {
  AGENT_CHAT_CREATION_RECIPES,
  resolveAgentChatRuntimeVisibility,
} from "./features/app-shell/auxiliary-workbench/agentChatCreationRecipes";
import { useSubThemeCatalog, useSubThemeNativeMenu } from "./features/themes/useSubThemeCatalog";
import {
  MAX_PROJECT_SWITCHER_EXPANDED_WIDTH,
  MIN_PROJECT_SWITCHER_EXPANDED_WIDTH,
  ProjectSwitcherRail,
  resolveProjectSwitcherCompactWidth,
  resolveProjectSwitcherRailWidth,
} from "./features/app-shell/ProjectSwitcherRail";
import {
  ProjectEntryFlow,
  useProjectEntryFlow,
} from "./features/app-shell/ProjectEntryFlow";
import { useProjectSwitcherSurface } from "./features/app-shell/useProjectSwitcherSurface";

const AgentChatWorkbenchItem = lazy(loadAgentChatWorkbenchItem);
const AgentChatHistoryBrowser = lazy(loadAgentChatHistoryBrowser);
const EMPTY_WORKSPACE_FOLDERS: readonly WorkspaceFolder[] = Object.freeze([]);

export function App() {
  return <AppContent />;
}

function AppContent() {
  const { locale, t } = useLocalization();
  const desktopUpdates = useDesktopUpdates();
  const [activeView, setActiveView] = useState<DesktopView>("data");
  const lastProjectViewRef = useRef<ProjectDesktopView>("data");
  const subThemeCatalog = useSubThemeCatalog();
  useDesktopPreferenceEffects(subThemeCatalog.snapshot);
  const { resolvedAppearance, resolvedTheme, darkThemePreset, lightThemePreset } = useDesktopAppearance();
  const aiEditAssistEnabled = useDesktopPreference(s => s.aiEditAssistEnabled);
  const createNewMenuSettings = useDesktopPreference(s => s.createNewMenuSettings);
  const explorerWidth = useDesktopPreference(s => s.explorerWidth);
  const enableMultiRootWorkspaces = useDesktopPreference(s => s.experimentalSettings.enableMultiRootWorkspaces);
  const enableViewerPlugins = useDesktopPreference(s => s.experimentalSettings.enableViewerPlugins);
  const enableOtherAppImports = useDesktopPreference(s => s.experimentalSettings.enableOtherAppImports);
  const enablePayments = useDesktopPreference(s => s.experimentalSettings.enablePayments);
  const enableAlwaysShowOnboardingCoachmarks = useDesktopPreference(s => s.experimentalSettings.enableAlwaysShowOnboardingCoachmarks);
  const enableEditorTabsInHeader = useDesktopPreference(s => s.experimentalSettings.enableEditorTabsInHeader);
  const enableWorkbenchTabsInHeader = useDesktopPreference(s => s.experimentalSettings.enableWorkbenchTabsInHeader);
  // The Project switcher experiment. While the rail is the switcher it owns
  // the Project's name, its place and the switch between Projects, so the
  // Header states none of the three.
  const railOwnsProject = useProjectSwitcherSurface() === "rail";
  // macOS opens Settings from the application menu (PuppyOne > Settings…), so
  // the sidebar carries no footer bar there. Other platforms have no such menu.
  const sidebarFooterVisible = useDesktopPlatformCapabilities()?.platform !== "macos";
  const enablePuppyFlowFiles = useDesktopPreference(s => s.experimentalSettings.enablePuppyFlowFiles);
  const filesVisibilitySettings = useDesktopPreference(s => s.filesVisibilitySettings);
  const interfaceStyle = useDesktopPreference(s => s.interfaceStyle);
  const rightSidebarOpen = useDesktopPreference(s => s.rightSidebarOpen);
  const terminalToolEnabled = useDesktopPreference(s => s.rightSidebarToolsSettings.enabled.terminal);
  const rightSidebarWidth = useDesktopPreference(s => s.rightSidebarWidth);
  const rightSidebarSurface = useDesktopPreference(s => s.rightSidebarSurface);
  const hiddenTerminalAgentIds = useDesktopPreference(s => s.localAgentsSettings.hiddenTerminalAgentIds);
  const sidebarCollapsed = useDesktopPreference(s => s.sidebarCollapsed);
  const diffMarkers = useDesktopPreference(s => s.diffMarkers);
  const markdownPresentation = useDesktopPreference(s => s.markdownPresentation);
  const pointerCursors = useDesktopPreference(s => s.pointerCursors);
  const showFileIcons = useDesktopPreference(s => s.showFileIcons);
  const setRightSidebarWidth = useDesktopPreference(s => s.setRightSidebarWidth);
  const setRightSidebarSurface = useDesktopPreference(s => s.setRightSidebarSurface);
  const setSidebarCollapsed = useDesktopPreference(s => s.setSidebarCollapsed);
  const setRightSidebarOpen = useDesktopPreference(s => s.setRightSidebarOpen);
  const setAgentPreferredRuntime = useDesktopPreference(s => s.setAgentPreferredRuntime);
  const setProjectSwitcherExpanded = useDesktopPreference(s => s.setProjectSwitcherExpanded);
  const typographyPreferences = useDesktopPreference(s => s.typographyPreferences);
  const projectSwitcherWidth = useDesktopPreference(s => s.projectSwitcherWidth);
  const setSubThemeId = useDesktopPreference(s => s.setSubThemeId);
  const loadingPlaceholderStyle = useDesktopPreference(s => s.loadingPlaceholderStyle);
  const projectSwitcherExpanded = useDesktopPreference(s => s.projectSwitcherExpanded);
  const setProjectSwitcherWidth = useDesktopPreference(s => s.setProjectSwitcherWidth);
  const multiRootWorkspacesEnabled = enableMultiRootWorkspaces;
  useSubThemeNativeMenu({
    snapshot: subThemeCatalog.snapshot,
    rootThemeId: interfaceStyle,
    colorMode: resolvedAppearance.effectiveColorMode,
    selectedSubThemeId: resolvedAppearance.subThemeId,
    onSubThemeChange: setSubThemeId,
  });
  const fontCatalog = useTypographyCatalog();
  const typography = useTypographyRuntime(
    typographyPreferences,
    fontCatalog,
    locale,
  );
  const projectSwitcherCompactWidth = resolveProjectSwitcherCompactWidth(
    TYPOGRAPHY_SCALE_METRICS[typography.scale].geometry.controlSize,
  );
  const projectSwitcherExpandedWidth = resolveProjectSwitcherRailWidth(
    true,
    projectSwitcherWidth,
  );
  const setProjectSwitcherCollapsed = useCallback(
    (collapsed: boolean) => setProjectSwitcherExpanded(!collapsed),
    [setProjectSwitcherExpanded],
  );
  // An account is not Cloud: the PuppyOne account, its session and the compute
  // it pays for are available whenever the build has accounts. Cloud projects
  // and the Cloud Computer stay hidden until the user opts into the experiment.
  const accountAvailable = useAccountAvailable();
  const paymentsEnabled = usePaymentsExperience();
  const hostDevicesEnabled = useHostDevicesEnabled();
  const cloudEnabled = useCloudEnabled();
  // The remaining experiment only changes the presentation of incoming Git work.
  const projectReachEnabled = useProjectReachExperience();
  const {
    cloudSession,
    cloudAuthStatus,
    cloudSessionRestoring,
    handleCloudSessionChange: updateCloudSession,
  } = useDesktopCloudSession(accountAvailable);
  const desktopCloudApiBaseUrl = useMemo(() => getDesktopCloudApiBaseUrl(), []);
  const activeCloudSession = useMemo(() => getCloudAuthSession(resolveCloudAuthState({
    cloudSession: cloudAuthStatus === "authenticated" || cloudAuthStatus === "refreshing"
      || cloudAuthStatus === "offline-authenticated" ? cloudSession : null,
    sessionRestoring: cloudSessionRestoring,
    environment: { apiBaseUrl: desktopCloudApiBaseUrl, source: "default", cloudRemote: null },
  })), [cloudAuthStatus, cloudSession, cloudSessionRestoring, desktopCloudApiBaseUrl]);
  const hostAccountId = activeCloudSession?.user_id ?? null;
  const hostSessionGeneration = activeCloudSession?.session_generation ?? null;
  useEffect(() => {
    if (!hostDevicesEnabled || !window.puppyoneDesktop || !hostAccountId || !hostSessionGeneration) return;
    void window.puppyoneDesktop.connectHostDevice({ userId: hostAccountId, generation: hostSessionGeneration })
      .catch(() => {
        // The connector retries transport outages; local folders stay available.
      });
  }, [hostDevicesEnabled, hostAccountId, hostSessionGeneration]);
  // Another computer's folder is part of this window's project state, not a side mode.
  const shownHostFolder = useWindowProject((project) => project.shown === "host" ? project.host : null);
  useEffect(() => {
    const host = windowProjectStore.getState().host;
    // A different account or deployment never keeps another account's folder open.
    if (host && (host.ref.accountId !== hostAccountId
      || normalizeCloudApiBaseUrl(host.ref.deployment) !== normalizeCloudApiBaseUrl(desktopCloudApiBaseUrl))) closeHostFolder();
  }, [hostAccountId, desktopCloudApiBaseUrl]);
  const accountCloud = useAccountCloudWorkspace({ enabled: cloudEnabled, session: activeCloudSession, apiBaseUrl: desktopCloudApiBaseUrl,
    shown: useWindowProject((project) => project.shown === "cloud" ? "cloud" : "local"), onShow: showWindowProject });
  const cloudWorkspaceActive = accountCloud.active;
  const { useLocal: returnToLocalWorkspace } = accountCloud;
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const projectEntryFlow = useProjectEntryFlow();
  const cancelProjectNavigationRef = useRef(() => {});
  const {
    addProject,
    addExistingProject,
    workspaceEntryIntent,
    consumeWorkspaceEntryIntent,
    chooseProjectLocation,
    clearWorkspace,
    importSource,
    connectImportSource,
    listImportResources,
    listAppFolders,
    addAppFolders,
    cancelImportSource,
    onImportSourceProgress,
    createProject,
    defaultProjectLocation,
    forgetActiveWorkspace,
    handleWorkspaceOpenResult,
    openDroppedWorkspace,
    openFolder,
    openWorkspacePath,
    recentWorkspaceItems,
    recentWorkspacesSettled,
    removeWorkspaceFromRecents,
    renameProject,
    removeProject,
    refreshRecentWorkspaceList,
    restoreWorkspaceError,
    restoringProject,
    restoringWorkspace,
    initialCloudProject,
    setRestoreWorkspaceError,
    setWorkspaces,
    workbenchWorkspace,
    workspace,
    workspaces,
  } = useWorkspaceLifecycle({
    multiRootWorkspacesEnabled,
    onWorkspaceActivated: useCallback(() => {
      returnToLocalWorkspace();
      setSwitcherOpen(false);
    }, [returnToLocalWorkspace]),
    onWorkspaceCleared: useCallback(() => {
      setActiveView("data");
      setSwitcherOpen(false);
    }, []),
    onWorkspaceOpenSettled: useCallback(() => {
      setSwitcherOpen(false);
    }, []),
  });
  const projectCatalog = useHomepageCloudProjects({
    visible: !restoringWorkspace,
    enabled: cloudEnabled, session: activeCloudSession, restoring: cloudSessionRestoring, apiBaseUrl: desktopCloudApiBaseUrl,
    local: recentWorkspaceItems,
  });
  // On the Homepage, a project whose folder moved, was renamed or whose disk is away
  // says so under its name, and asks what to do instead of failing to open.
  const homepageLocalPaths = useMemo(
    () => (workspace ? [] : projectCatalog.items.flatMap((item) => (item.localPath ? [item.localPath] : []))),
    [workspace, projectCatalog.items],
  );
  const homepageFolderAvailability = useFolderAvailability(homepageLocalPaths, !workspace);
  const unavailableHomeProjects = useMemo(() => new Map([...homepageFolderAvailability.unavailable]
    .map(([folderPath, status]) => [folderPath, folderStatusCaption(t, status)])), [homepageFolderAvailability.unavailable, t]);
  const [unavailableHomeProjectPath, setUnavailableHomeProjectPath] = useState<string | null>(null);
  const surfaceAppearance = useMemo(() => resolveSurfaceAppearance({
    appearance: resolvedAppearance,
    typography,
    markdownPresentation,
    loadingPlaceholderStyle,
    lightThemePreset,
    darkThemePreset,
    pointerCursors,
    showFileIcons,
    diffMarkers,
  }), [
    darkThemePreset,
    diffMarkers,
    lightThemePreset,
    markdownPresentation,
    pointerCursors,
    showFileIcons,
    loadingPlaceholderStyle,
    resolvedAppearance,
    typography,
  ]);
  const createNewItems = useMemo(
    () => resolveVisibleCreateNewMenuItems(createNewMenuSettings, { enablePuppyFlowFiles }),
    [createNewMenuSettings, enablePuppyFlowFiles],
  );
  const agentChatRuntimeVisibility = useMemo(() => {
    return resolveAgentChatRuntimeVisibility(AGENT_CHAT_CREATION_RECIPES, {
      hiddenLocalAgentIds: hiddenTerminalAgentIds,
    });
  }, [hiddenTerminalAgentIds]);
  // Settings opens on Account, the first row of the first group. It is the
  // page a user most often came here for — who am I signed in as, and what am
  // I paying — and the only one that is always available, with or without a
  // project, signed in or out.
  const [activeSettingsSection, setActiveSettingsSection] = useState<SettingsSection>("account");
  const [settingsDialogOpen, setSettingsDialogOpen] = useState(false);
  const [focusSpaceInvite, setFocusSpaceInvite] = useState(false);
  // The Space a Settings opener named; null lets Settings take the open project's or the account's own.
  const [settingsSpaceRequest, setSettingsSpaceRequest] = useState<string | null>(null);
  const [creatingSpace, setCreatingSpace] = useState(false);
  const [pluginsDialogOpen, setPluginsDialogOpen] = useState(false);
  const [cloudDialogOpen, setCloudDialogOpen] = useState(false);
  const [cloudPublishTarget, setCloudPublishTarget] = useState<CloudSpacePublishTarget | null>(null);
  const cloudSpaces = useCloudSpaces({ enabled: cloudEnabled, visible: !restoringWorkspace,
    session: activeCloudSession, apiBaseUrl: desktopCloudApiBaseUrl });
  const currentProjectId = cloudWorkspaceActive && accountCloud.context.status === "resolved"
    ? accountCloud.context.projectId
    : null;
  const settingsSpace = resolveSettingsSpace({ account: projectCatalog.account, spaces: cloudSpaces.spaces,
    projectId: currentProjectId, items: projectCatalog.items, requestedId: settingsSpaceRequest });
  const [titlebarTabHost, setTitlebarTabHost] = useState<HTMLDivElement | null>(null);
  const [workspaceRefreshToken, setWorkspaceRefreshToken] = useState<WorkspaceContentChange>({
    sequence: 0,
    entries: [],
  });
  const [workspaceAtomicRefreshToken, setWorkspaceAtomicRefreshToken] = useState(0);
  // A folder of this window that moved, was renamed or whose disk is away is shown empty
  // and said in a notice, while the window's other folders keep working.
  const windowFolderPaths = useMemo(
    () => workbenchWorkspace?.folders.map((folder) => folder.workspace.path) ?? [],
    [workbenchWorkspace],
  );
  const windowFolderAvailability = useFolderAvailability(windowFolderPaths, Boolean(workbenchWorkspace));
  const unavailableFolderKey = [...windowFolderAvailability.unavailable.keys()].join("\n");
  const refreshWindowFolderAvailability = windowFolderAvailability.refresh;
  const workbenchDataService = useMemo(
    () => (workbenchWorkspace ? createWorkbenchDataService(workbenchWorkspace, {
      unavailableFolderPaths: new Set(unavailableFolderKey ? unavailableFolderKey.split("\n") : []),
      unavailableFolderMessage: t("shell.folderStatus.fileUnavailable"),
      onFolderReadFailed: () => { void refreshWindowFolderAvailability(); },
    }) : null),
    [workbenchWorkspace, unavailableFolderKey, refreshWindowFolderAvailability, t],
  );
  const dataPort = useMemo(
    () => (workbenchDataService
      ? withEditorDocumentOperations(createExplorerDataPort(workbenchDataService.dataPort, filesVisibilitySettings))
      : null),
    [filesVisibilitySettings, workbenchDataService],
  );
  const documentStorageIdentity = dataPort?.documentPersistence?.storageIdentity ?? null;
  const resolveEditorResource = useCallback((path: string) => {
    if (!workbenchDataService) return null;
    const resolved = workbenchDataService.tryResolveResource(path);
    if (!resolved) return null;
    if (!resolved.providerPath) return null;
    return {
      rootUri: resolved.folder.uri,
      resourcePath: resolved.providerPath,
      hostPath: path,
    };
  }, [workbenchDataService]);
  const resolveWorkspaceResource = useCallback((path: string | null) => {
    if (!path || !workbenchDataService) return null;
    return workbenchDataService.tryResolveResource(path);
  }, [workbenchDataService]);
  const resolveAgentWorkspaceReference = useCallback(async (resource: string) => {
    if (!workbenchDataService || !isDataResourceUri(resource)) return null;
    try {
      const resolved = workbenchDataService.resolveResource(resource);
      const loadVisualPreview = resolved.providerPath
        && isPreviewableAgentImagePath(resolved.providerPath)
        && workbenchDataService.dataPort.getFileUrl
        ? async () => {
            const url = await workbenchDataService.dataPort.getFileUrl!(resource, { purpose: "file-preview" });
            return {
              url,
              release: () => {
                void Promise.resolve(workbenchDataService.dataPort.revokeFileUrl?.(url)).catch(() => undefined);
              },
            };
          }
        : undefined;
      return {
        workspaceRoot: resolved.folder.workspace.path,
        referencePath: resolved.providerPath ?? ".",
        ...(loadVisualPreview ? { loadVisualPreview } : {}),
      };
    } catch {
      return null;
    }
  }, [workbenchDataService]);
  const editorWorkbench = useDesktopEditorWorkbench(
    workspace,
    dataPort?.resolveNode ?? null,
    workbenchWorkspace?.folders[0]?.uri ?? null,
    resolveEditorResource,
    workbenchWorkspace?.id ?? null,
  );
  const activeDocumentPath = editorWorkbench.activePath;
  const explorerPinsProjectKey = getExplorerPinsProjectKey(workspace, workbenchWorkspace?.folders ?? []);
  const handleResourceMoved = useCallback(async (previousPath: string, nextPath: string) => {
    editorWorkbench.rebaseResource(previousPath, nextPath);
    explorerPinsStore.rebase(explorerPinsProjectKey, previousPath, nextPath);
  }, [editorWorkbench, explorerPinsProjectKey]);
  const handleResourceDeleted = useCallback(async (path: string) => {
    editorWorkbench.closeUnderResource(path);
    explorerPinsStore.removeUnder(explorerPinsProjectKey, path);
  }, [editorWorkbench, explorerPinsProjectKey]);
  const [activeExplorerNode, setActiveExplorerNode] = useProjectExplorerSelection(workspace);
  const activeDocumentResource = resolveWorkspaceResource(activeDocumentPath);
  const currentActiveDocumentPath = activeDocumentResource ? activeDocumentPath : null;
  const focusedWorkspaceResource = resolveWorkspaceResource(
    currentActiveDocumentPath ?? activeExplorerNode?.path ?? null,
  );
  const focusedWorkspaceFolder = focusedWorkspaceResource?.folder
    ?? workbenchWorkspace?.folders[0]
    ?? null;
  const focusedWorkspace = focusedWorkspaceFolder?.workspace ?? workspace;
  const auxiliarySurfaceRef = useRef<HTMLDivElement>(null);
  const blurAuxiliarySurfaceFocus = useCallback(() => {
    const activeElement = document.activeElement;
    if (
      activeElement instanceof HTMLElement
      && auxiliarySurfaceRef.current?.contains(activeElement)
    ) {
      activeElement.blur();
    }
  }, []);
  const closeProjectMenu = useCallback(() => setSwitcherOpen(false), []);
  const gitPresentation = useGitPresentation({
    workspaceScope: focusedWorkspace?.path ?? null,
    sidebarOpen: rightSidebarOpen,
    sidebarSurface: rightSidebarSurface,
    setSidebarOpen: setRightSidebarOpen,
    setSidebarSurface: setRightSidebarSurface,
    onReveal: closeProjectMenu,
    beforeOpenSidebar: blurAuxiliarySurfaceFocus,
  });
  const handleRemoveProject = useCallback(async (folder: WorkspaceFolder) => {
    if (documentStorageIdentity) {
      await closeDocumentWorkingCopiesUnderResource(documentStorageIdentity, folder.uri);
    }
    editorWorkbench.closeUnderResource(folder.uri);
    if (activeExplorerNode?.workspaceFolderId === folder.id) setActiveExplorerNode(null);
    await removeProject(folder.workspace.path);
  }, [activeExplorerNode?.workspaceFolderId, documentStorageIdentity, editorWorkbench, removeProject, setActiveExplorerNode]);
  const activeExplorerPath = activeExplorerNode?.path ?? currentActiveDocumentPath;
  const activateDataNode = useCallback((node: DataNode) => {
    setActiveExplorerNode(node);
    if (isDocumentDataNode(node)) editorWorkbench.openDocument(node);
  }, [editorWorkbench, setActiveExplorerNode]);
  const [documentNavigationError, setDocumentNavigationError] = useState<string | null>(null);
  const documentNavigationRequestRef = useRef(0);
  const desktopViewNavigationRequestRef = useRef(0);
  const drainWorkspaceNavigation = useCallback(async (): Promise<boolean> => {
    // Navigation retains document models, outstanding saves, and root watches.
    setDocumentNavigationError(null);
    return true;
  }, []);
  const switcherRef = useRef<HTMLDivElement>(null);
  const desktopTerminalEnabled = isDesktopTerminalEnabled({ terminalToolEnabled });

  const refreshWorkspaceContent = useCallback((
    paths: readonly string[] | string | null = null,
    workspaceFolderId: string | null = null,
    presentation: "incremental" | "atomic" = "incremental",
  ) => {
    setWorkspaceRefreshToken((current) => appendWorkbenchWorkspaceContentChange(
      current,
      workbenchWorkspace,
      { paths, workspaceFolderId },
    ));
    if (presentation === "atomic") {
      setWorkspaceAtomicRefreshToken((current) => current + 1);
    }
  }, [workbenchWorkspace]);
  const refreshWorkspaceResources = useCallback((resources?: readonly string[]) => {
    setWorkspaceRefreshToken((current) => appendWorkbenchResourceContentChange(current, workbenchWorkspace, resources));
  }, [workbenchWorkspace]);
  const refreshWorkspaceContentFromGit = useCallback((
    presentation: "incremental" | "atomic" = "incremental",
  ) => {
    refreshWorkspaceContent(null, null, presentation);
  }, [refreshWorkspaceContent]);
  const git = useDesktopGitController({
    workspace: focusedWorkspace,
    gitChangesActive: gitPresentation.changesActive,
    gitHistoryActive: gitPresentation.historyActive,
    onWorkspaceContentChanged: refreshWorkspaceContentFromGit,
  });
  const invalidateGitStatus = git.invalidateGitStatus;
  const handleWorkspaceActivity = useCallback((folder: WorkspaceFolder) => {
    if (folder.workspace.path === focusedWorkspace?.path) {
      invalidateGitStatus("working-tree");
    }
  }, [focusedWorkspace?.path, invalidateGitStatus]);
  useWorkbenchWorkspaceContentWatch({
    folders: workbenchWorkspace?.folders ?? EMPTY_WORKSPACE_FOLDERS,
    storageIdentity: documentStorageIdentity,
    onWorkspaceContentChanged: refreshWorkspaceContent,
    onWorkspaceActivity: handleWorkspaceActivity,
  });
  const {
    activeGitStatus,
    gitCommitDetail,
    gitCommitDetailError,
    gitCommitDetailLoading,
    gitHistoryLoading,
    gitIncomingCount,
    gitOperationError,
    gitOperationLoading,
    gitStatusError,
    gitStatusLoading,
    gitStatusPath,
    gitWorkingFileDiff,
    gitWorkingFileDiffError,
    gitWorkingFileDiffLoading,
    pendingBranchSwitch,
    selectedGitCommitId,
    selectedGitWorkingFile,
    applyGitStatus,
    captureGitRepositoryContext,
    clearGitSelection,
    dismissGitOperationError,
    handleAbortGitOperation,
    handleCommitAndCheckoutBranch,
    handleCommitAndPushGit,
    handleCommitGit,
    handleContinueGitOperation,
    handleDiscardGitPaths,
    handleInitializeGitRepository,
    handlePublishGitBranch,
    handlePullGit,
    handlePushGit,
    handleStageAllGitChanges,
    handleStageAndCommitGit,
    handleStageGitPaths,
    handleStashAndCheckoutBranch,
    handleUnstageGitPaths,
    isGitRepositoryContextCurrent,
    refreshGitStatus,
    refreshGitStatusWithFetch,
    selectGitCommit,
    selectGitWorkingFile,
    setBranchSwitcherOpen,
    setGitOperationError,
    setGitOperationLoading,
    setPendingBranchSwitch,
  } = git;
  const openSettingsDialog = useCallback((section?: SettingsSection, invite = false) => {
    if (section) setActiveSettingsSection(section);
    setFocusSpaceInvite(invite);
    setSettingsSpaceRequest(null);
    setSettingsDialogOpen(true);
    setPluginsDialogOpen(false);
    setCloudDialogOpen(false);
    setSwitcherOpen(false);
    setBranchSwitcherOpen(false);
  }, [setBranchSwitcherOpen]);
  const closeSettingsDialog = useCallback(() => setSettingsDialogOpen(false), []);
  /** Settings on one Space, named by the control that opened it. */
  const openSpaceSettings = useCallback((spaceId: string, invite = false) => {
    openSettingsDialog("space", invite);
    setSettingsSpaceRequest(spaceId);
  }, [openSettingsDialog]);
  const openPluginsDialog = useCallback(() => {
    if (!enableViewerPlugins) return;
    setActiveView("data");
    setPluginsDialogOpen(true);
    setSettingsDialogOpen(false);
    setCloudDialogOpen(false);
    setSwitcherOpen(false);
    setBranchSwitcherOpen(false);
  }, [enableViewerPlugins, setBranchSwitcherOpen]);
  const closePluginsDialog = useCallback(() => setPluginsDialogOpen(false), []);
  const openCloudPublish = useCallback(() => {
    if (!cloudEnabled) return;
    setCloudPublishTarget(null);
    setActiveView("data");
    setCloudDialogOpen(true);
    setSettingsDialogOpen(false);
    setPluginsDialogOpen(false);
    setSidebarCollapsed(false);
    setSwitcherOpen(false);
    setBranchSwitcherOpen(false);
  }, [cloudEnabled, setBranchSwitcherOpen, setSidebarCollapsed]);
  const closeCloudDialog = useCallback(() => {
    setCloudPublishTarget(null);
    setCloudDialogOpen(false);
  }, []);

  useEffect(() => {
    const handleSettingsShortcut = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key !== ",") return;
      event.preventDefault();
      openSettingsDialog();
    };
    window.addEventListener("keydown", handleSettingsShortcut);
    return () => window.removeEventListener("keydown", handleSettingsShortcut);
  }, [openSettingsDialog]);
  useEffect(() => window.puppyoneDesktop?.onSettingsRequested?.(() => openSettingsDialog()), [openSettingsDialog]);

  const {
    puppyoneConfig,
    puppyoneConfigError,
    puppyoneConfigLoading,
    puppyoneConfigSaving,
    handlePuppyoneConfigChange: savePuppyoneConfig,
  } = usePuppyoneConfig(focusedWorkspace?.path ?? null);
  const workspaceKey = useMemo(
    () => workbenchWorkspace?.id ?? "no-workspace",
    [workbenchWorkspace?.id],
  );
  const latestAiEditRequest = useAiEditReviewRequest({
    aiEditAssistEnabled,
    onWorkspaceContentChanged: refreshWorkspaceContent,
    workspace: focusedWorkspace,
    workspaceRootUri: focusedWorkspaceFolder?.uri ?? null,
  });
  const activeAiEditRequest = aiEditAssistEnabled ? latestAiEditRequest : null;
  const enterDataView = useCallback(() => {
    setActiveView("data");
    setSidebarCollapsed(false);
    setSwitcherOpen(false);
    setBranchSwitcherOpen(false);
  }, [setBranchSwitcherOpen, setSidebarCollapsed]);
  const {
    createEntryDraft,
    nodeActionMenu,
    fileClipboardController,
    resetDataNodeActions,
    setCreateEntryDraft,
    setNodeActionMenu,
    openCreateEntryMenu,
    openNodeActionMenu,
    createEntry,
    renameNodeFromMenu,
    deleteNodeFromMenu,
    copyNodePathFromMenu,
    revealNodeInFinderFromMenu,
    openNodeInDefaultAppFromMenu,
  } = useDataNodeActions({
    dataPort,
    getPathForCopy: workbenchDataService?.getPathForCopy,
    onEnterDataView: enterDataView,
    onLocalWorkspaceContentChanged: refreshGitStatus,
    onWorkspaceContentChanged: refreshWorkspaceResources,
    onResourceDeleted: handleResourceDeleted,
    onResourceMoved: handleResourceMoved,
    onActivateNode: activateDataNode,
    setActiveExplorerNode,
    workspace,
  });

  useEffect(() => {
    if (!enableViewerPlugins) setPluginsDialogOpen(false);
  }, [enableViewerPlugins]);

  useEffect(() => {
    if (!isSettingsSectionAvailable(activeSettingsSection, {
      cloudEnabled,
      paymentsEnabled,
      accountAvailable,
      otherAppImportsEnabled: enableOtherAppImports,
      hostDevicesEnabled,
      currentSpaceAvailable: Boolean(settingsSpace?.id),
    })) {
      setActiveSettingsSection(accountAvailable ? "account" : "general");
    }
  }, [accountAvailable, activeSettingsSection, cloudEnabled, paymentsEnabled, settingsSpace?.id, enableOtherAppImports, hostDevicesEnabled]);

  useEffect(() => {
    const preventFileDropNavigation = (event: DragEvent) => {
      event.preventDefault();
    };

    window.addEventListener("dragover", preventFileDropNavigation);
    window.addEventListener("drop", preventFileDropNavigation);
    return () => {
      window.removeEventListener("dragover", preventFileDropNavigation);
      window.removeEventListener("drop", preventFileDropNavigation);
    };
  }, []);

  useEffect(() => {
    setGitOperationError(null);
    setGitOperationLoading(null);
    setBranchSwitcherOpen(false);
    resetDataNodeActions();
  }, [resetDataNodeActions, setBranchSwitcherOpen, setGitOperationError, setGitOperationLoading, workspace?.path]);

  const cloudResolutionInputsLoading = shouldBlockWorkspaceCloudResolution({
    gitStatusError,
    gitStatusPath,
    workspacePath: focusedWorkspace?.path ?? null,
  });

  const {
    cloudInitializationLoading: cloudBackupLoading,
    cloudInitializationError: cloudPublishError,
    cloudInitializationNotice: cloudPublishNotice,
    cloudInitializationOutcome: cloudPublishOutcome,
    cloudInitializationProgress: cloudPublishProgress,
    cloudInitializationState: cloudPublishState,
    cloudInitializationStateLoading: cloudPublishStateLoading,
    handleCleanupCloudInitialization: handleAbandonPuppyoneBackup,
    handleStartCloudInitialization: handleStartPuppyoneBackup,
    cloudInitializationPending: pendingCloudBackupSetup,
  } = useCloudInitialization({
    activeCloudSession,
    applyGitStatus,
    captureGitRepositoryContext,
    clearGitSelection,
    cloudEnabled,
    desktopCloudApiBaseUrl,
    isGitRepositoryContextCurrent,
    refreshWorkspaceContent,
    workspace,
  });


  const [cloudResolutionRefreshKey, setCloudResolutionRefreshKey] = useState(0);
  const revalidateRepositoryContext = useCallback(() => setCloudResolutionRefreshKey((value) => value + 1), []);
  const projectCloudContext = useCurrentRepositoryCloudContext({
    workspace: focusedWorkspace,
    activeGitStatus,
    activeCloudSession,
    cloudEnabled,
    desktopCloudApiBaseUrl,
    resolutionInputsLoading: cloudResolutionInputsLoading,
    refreshKey: cloudResolutionRefreshKey,
    updateCloudSession,
  });
  const resolvedCloudProjectId = getResolvedCloudProjectId(projectCloudContext);
  const nativeCloudWorkbench = useNativeCloudWorkbench({
    context: accountCloud.context,
    prepared: accountCloud.prepared,
    session: activeCloudSession,
    apiBaseUrl: desktopCloudApiBaseUrl,
    active: cloudWorkspaceActive,
    filesVisibilitySettings,
  });
  const accountCloudPresentation = useAccountCloudWorkspacePresentation({
    workbench: nativeCloudWorkbench,
    onOpenSettings: openSettingsDialog, settingsOpen: settingsDialogOpen,
    showWorkspaceNavigation: !railOwnsProject && sidebarFooterVisible,
    sidebarUtility: railOwnsProject || !sidebarFooterVisible
      ? undefined
      : <DesktopHelpLauncher appearance={surfaceAppearance} />,
  });
  const cloudAgent = useCloudAgentWorkspace({ context: accountCloud.context, session: activeCloudSession,
    apiBaseUrl: desktopCloudApiBaseUrl, active: cloudWorkspaceActive, onPublication: nativeCloudWorkbench.refresh });
  const cloudSidebar = useCloudWorkspaceSidebar({ context: accountCloud.context, session: activeCloudSession,
    apiBaseUrl: desktopCloudApiBaseUrl, active: cloudWorkspaceActive, agent: cloudAgent });
  const closeCloudSidebar = cloudSidebar.close;
  const closeWorkspaceSidebars = useCallback(() => {
    blurAuxiliarySurfaceFocus();
    setRightSidebarOpen(false);
    closeCloudSidebar();
  }, [blurAuxiliarySurfaceFocus, closeCloudSidebar, setRightSidebarOpen]);
  const repositoryCloudInitializationPending = cloudBackupLoading || cloudPublishStateLoading || Boolean(cloudPublishState);
  const cancelAccountCloudOpen = accountCloud.cancel;
  const cancelCloudWorkspaceSwitch = useCallback(() => {
    closeWorkspaceSidebars();
    cancelAccountCloudOpen();
  }, [cancelAccountCloudOpen, closeWorkspaceSidebars]);
  // A local folder and its Cloud project are two projects (puppy-issues
  // ADR-001). Asking for the folder's Cloud project opens that other project,
  // starts putting the folder in the Cloud, or shows the notice saying why it
  // cannot be opened from here. The folder itself is never replaced or blocked.
  const [dismissedCloudNoticeKey, setDismissedCloudNoticeKey] = useState<string | null>(null);
  /** The folder whose Cloud link is being ended, while that dialog is open. */
  const [disconnectingCloudLinkPath, setDisconnectingCloudLinkPath] = useState<string | null>(null);
  const selectCloudProjectRef = useRef<(projectId: string) => Promise<void>>(async () => {});
  const openCloudWorkspace = useCallback(() => {
    if (!cloudEnabled) return;
    const entry = resolveLocalFolderCloudEntry(projectCloudContext, {
      signedIn: Boolean(activeCloudSession),
      publishPending: repositoryCloudInitializationPending,
    });
    if (entry.kind === "open") {
      void selectCloudProjectRef.current(entry.projectId);
      return;
    }
    if (entry.kind === "explain") {
      // An outage may have passed; check again while the notice explains.
      if (projectCloudContext.status === "temporarily-unavailable") revalidateRepositoryContext();
      setDismissedCloudNoticeKey(null);
      return;
    }
    openCloudPublish();
  }, [activeCloudSession, cloudEnabled, openCloudPublish, projectCloudContext, repositoryCloudInitializationPending,
    revalidateRepositoryContext]);
  const openLocalWorkspace = useCallback(() => {
    cancelProjectNavigationRef.current();
    closeWorkspaceSidebars();
    returnToLocalWorkspace();
    setCloudDialogOpen(false);
    setBranchSwitcherOpen(false);
  }, [closeWorkspaceSidebars, returnToLocalWorkspace, setBranchSwitcherOpen]);

  useEffect(() => {
    if (cloudWorkspaceActive) resetDataNodeActions();
  }, [cloudWorkspaceActive, resetDataNodeActions]);
  useEffect(() => {
    if (activeView === "cloud") {
      // A legacy Cloud view restores the publish task, never the retired Hub.
      // New publishes own only their result state and do not navigate here.
      setActiveView("data");
      if (cloudEnabled) setCloudDialogOpen(true);
      return;
    }
    if (!cloudEnabled) setCloudDialogOpen(false);
    if (activeView === "git") {
      setActiveView("data");
    }
  }, [activeView, cloudEnabled]);


  // The window shows one project: a local folder, or a Cloud project opened as
  // its own project. Nothing switches one project between the two.
  const workspaceLocation = cloudWorkspaceActive ? "cloud" : "local";
  const cloudHeaderActive = cloudWorkspaceActive;
  const localRightSidebarActive = !cloudWorkspaceActive;
  const rightSidebarContentVisible = rightSidebarOpen && localRightSidebarActive;
  const agentSidebarOpen = rightSidebarContentVisible && rightSidebarSurface === "chat";
  const handleLocalRightSidebarOpenChange = useCallback((open: boolean) => {
    if (!open || localRightSidebarActive) setRightSidebarOpen(open);
  }, [localRightSidebarActive, setRightSidebarOpen]);
  // The first publish outlives its dialog; the Header carries it from there
  // and is the way back to it.
  const cloudPublishHeader = useCloudPublishHeaderStatus({
    progress: cloudPublishProgress,
    outcome: cloudPublishOutcome,
    // A saved, unfinished publish (including one from before the app last
    // quit) stays visible until it is continued or its empty project deleted.
    pausedStage: cloudPublishState && !cloudPublishProgress ? resolvePausedStage(cloudPublishState) : null,
    pausedDiscard: cloudPublishState ? isCleanupRequested(cloudPublishState) : false,
    surfaceOpen: cloudDialogOpen,
  });
  const acknowledgeCloudPublishHeader = cloudPublishHeader.acknowledge;
  const reopenCloudPublish = useCallback(() => {
    acknowledgeCloudPublishHeader();
    openCloudPublish();
  }, [acknowledgeCloudPublishHeader, openCloudPublish]);
  useEffect(() => {
    if (accountCloud.opening && (cloudDialogOpen || settingsDialogOpen || pluginsDialogOpen)) {
      cancelCloudWorkspaceSwitch();
    }
  }, [cancelCloudWorkspaceSwitch, cloudDialogOpen, accountCloud.opening, pluginsDialogOpen, settingsDialogOpen]);

  const [homepageListHeld, holdHomepageList] = useHomepageListHold();
  const [homepagePlaceFocus, setHomepagePlaceFocus] = useState<HomepagePlaceFocus | null>(null);
  const goToHomepage = useCallback(async () => {
    cancelProjectNavigationRef.current();
    try {
      if (!await drainWorkspaceNavigation()) return;
      const refreshed = refreshRecentWorkspaceList();
      holdHomepageList(refreshed);
      await showHomepage();
      closeHostFolder();
      cancelCloudWorkspaceSwitch();
      returnToLocalWorkspace();
      clearWorkspace();
      setSwitcherOpen(false);
      setBranchSwitcherOpen(false);
      setRightSidebarOpen(false);
      resetDataNodeActions();
      setRestoreWorkspaceError(null);
      await refreshed;
    } catch (error) {
      setRestoreWorkspaceError(error instanceof Error ? error.message : String(error));
    }
  }, [
    cancelCloudWorkspaceSwitch,
    returnToLocalWorkspace,
    clearWorkspace,
    drainWorkspaceNavigation,
    holdHomepageList,
    refreshRecentWorkspaceList,
    resetDataNodeActions,
    setBranchSwitcherOpen,
    setRestoreWorkspaceError,
    setRightSidebarOpen,
  ]);

  const navigateDesktopView = useCallback((view: DesktopView) => {
    const requestId = ++desktopViewNavigationRequestRef.current;
    const commitNavigation = () => {
      if (requestId !== desktopViewNavigationRequestRef.current) return;
      setDocumentNavigationError(null);

      if (view === "cloud" && !cloudEnabled) {
        setActiveView("data");
        setSidebarCollapsed(false);
        setSwitcherOpen(false);
        return;
      }

      if (view === "cloud") {
        openCloudWorkspace();
        return;
      }

      setActiveView(view);
      setSidebarCollapsed(false);
      setSwitcherOpen(false);
    };

    void commitNavigation();
  }, [
    cloudEnabled,
    openCloudWorkspace,
    setSidebarCollapsed,
  ]);

  useEffect(() => {
    if (activeView !== "settings" && activeView !== "cloud") lastProjectViewRef.current = activeView;
  }, [activeView]);

  const handleActiveDataPathChange = useCallback(async (
    path: string | null,
    node: DataNode | null = null,
  ) => {
    const requestId = ++documentNavigationRequestRef.current;
    if (requestId !== documentNavigationRequestRef.current) return;
    setDocumentNavigationError(null);
    if (!path) {
      setActiveExplorerNode(null);
      return;
    }
    try {
      const resolvedNode = node ?? await dataPort?.resolveNode?.(path) ?? null;
      if (requestId !== documentNavigationRequestRef.current) return;
      if (!resolvedNode) {
        setDocumentNavigationError(`Unable to resolve workspace entry: ${path}`);
        return;
      }
      activateDataNode(resolvedNode);
      setActiveView("data");
    } catch (error) {
      if (requestId === documentNavigationRequestRef.current) {
        setDocumentNavigationError(error instanceof Error ? error.message : String(error));
      }
    }
  }, [activateDataNode, dataPort, setActiveExplorerNode]);
  const handleEditorClose = useCallback(async (editorId: string) => {
    try {
      const resourcePath = editorWorkbench.state.editors
        .find((editor) => editor.id === editorId)?.resource;
      if (!resourcePath) return;
      if (documentStorageIdentity) {
        await closeDocumentWorkingCopy({
          storageIdentity: documentStorageIdentity,
          resourcePath,
        });
      }
      editorWorkbench.close(editorId);
      setDocumentNavigationError(null);
    } catch (error) {
      setDocumentNavigationError(error instanceof Error ? error.message : String(error));
    }
  }, [documentStorageIdentity, editorWorkbench]);
  const handleEditorTabActivate = useCallback((editorId: string) => {
    editorWorkbench.activate(editorId);
    setActiveView("data");
    setDocumentNavigationError(null);
  }, [editorWorkbench]);
  useEffect(() => {
    const handleEditorShortcut = (event: KeyboardEvent) => {
      if (event.isComposing || cloudWorkspaceActive || activeView !== "data" || editorWorkbench.state.editors.length === 0) return;
      const platformModifier = event.metaKey || event.ctrlKey;
      if (platformModifier && !event.altKey && event.key.toLowerCase() === "w") {
        if (!editorWorkbench.activeEditorId) return;
        event.preventDefault();
        void handleEditorClose(editorWorkbench.activeEditorId);
        return;
      }
      if (event.ctrlKey && !event.metaKey && !event.altKey && event.key === "Tab") {
        event.preventDefault();
        const currentIndex = editorWorkbench.state.editors.findIndex(
          ({ id }) => id === editorWorkbench.activeEditorId,
        );
        const offset = event.shiftKey ? -1 : 1;
        const nextIndex = (currentIndex + offset + editorWorkbench.state.editors.length) % editorWorkbench.state.editors.length;
        editorWorkbench.activate(editorWorkbench.state.editors[nextIndex]!.id);
        return;
      }
    };
    window.addEventListener("keydown", handleEditorShortcut, true);
    return () => window.removeEventListener("keydown", handleEditorShortcut, true);
  }, [activeView, cloudWorkspaceActive, editorWorkbench, handleEditorClose]);
  const handleActiveDataNodeChange = useCallback((node: DataNode | null) => {
    setActiveExplorerNode((current) => (
      hasSameActiveDataNodeIdentity(current, node) ? current : node
    ));
  }, [setActiveExplorerNode]);

  const handlePuppyoneConfigChange = useCallback(async (nextConfig: PuppyoneWorkspaceConfig) => {
    const savedConfig = await savePuppyoneConfig(nextConfig);
    if (savedConfig) {
      refreshWorkspaceContent();
      await refreshGitStatus("configuration");
    }
    return savedConfig;
  }, [refreshGitStatus, refreshWorkspaceContent, savePuppyoneConfig]);

  const [workspaceSurfaceError, setWorkspaceSurfaceError] = useState<string | null>(null);

  useWorkspaceEntryBootstrap({
    intent: dataPort ? workspaceEntryIntent : null,
    dataPort,
    editorHydrated: editorWorkbench.hydrated,
    hasOpenEditors: editorWorkbench.state.editors.length > 0,
    folders: workbenchWorkspace?.folders ?? EMPTY_WORKSPACE_FOLDERS,
    openDocument: handleActiveDataPathChange,
    consume: consumeWorkspaceEntryIntent,
    onError: setWorkspaceSurfaceError,
  });

  const closeSwitcher = useCallback(() => {
    setSwitcherOpen(false);
  }, []);
  const externalFileOpen = useExternalFileOpen({
    dataPort,
    onActionSettled: closeSwitcher,
    onError: setWorkspaceSurfaceError,
    workspace: focusedWorkspace,
  });

  const handleCloudSessionChange = useCallback((session: DesktopCloudSession | null) => {
    if (!accountAvailable) return;

    updateCloudSession(session);
    if (!session) {
      if (settingsDialogOpen) {
        setActiveSettingsSection("account");
        return;
      }
      // Signing out with Cloud off leaves the user where they are.
      if (!cloudEnabled) return;
      setActiveView("data");
      setSidebarCollapsed(false);
      setSwitcherOpen(false);
    }
  }, [accountAvailable, cloudEnabled, setSidebarCollapsed, settingsDialogOpen, updateCloudSession]);

  const handleRemoveCloudRemote = useCallback(async (expectedRemotes?: readonly GitRemoteSummary[]) => {
    if (!focusedWorkspace) return;
    const context = captureGitRepositoryContext(focusedWorkspace.path);
    if (!context) throw new Error("The current repository is unavailable.");
    const refreshedStatus = await removeWorkspaceGitRemote(focusedWorkspace.path, "puppyone", expectedRemotes);
    if (!isGitRepositoryContextCurrent(context)) return;
    const currentConfig = puppyoneConfig
      ?? await readPuppyoneWorkspaceConfig(focusedWorkspace.path);
    if (!isGitRepositoryContextCurrent(context)) return;
    const configReferencesPuppyone = currentConfig.sync.sourceOfTruth.service === "puppyone"
      || currentConfig.sync.sourceOfTruth.remote === "puppyone"
      || currentConfig.backup.service === "puppyone"
      || currentConfig.backup.remote === "puppyone"
      || currentConfig.git.primaryRemote === "puppyone";
    // Initialize and Push intentionally keeps Cloud identity in Git. If this
    // workspace never opted into legacy sync preferences, removing the remote
    // must not create a new `.puppyone/config.json` file as a side effect.
    if (configReferencesPuppyone) {
      const nextConfig = mergePuppyoneWorkspaceConfig(currentConfig, {
        sync: {
          sourceOfTruth: { service: "github", remote: null, branch: null },
        },
        backup: {
          enabled: false,
          service: "github",
          remote: null,
          branch: null,
        },
        git: {
          primaryRemote: null,
          watchedBranch: null,
        },
      });
      const savedConfig = await handlePuppyoneConfigChange(nextConfig);
      if (!savedConfig) {
        throw new Error("The PuppyOne Git remote was removed, but Desktop could not update the local sync settings.");
      }
    }
    if (context && applyGitStatus(
      refreshedStatus,
      context,
      createRepositoryRefreshReason("configure-remote", "mutation"),
    )) {
      refreshWorkspaceContent();
    }
  }, [
    applyGitStatus,
    captureGitRepositoryContext,
    isGitRepositoryContextCurrent,
    handlePuppyoneConfigChange,
    puppyoneConfig,
    refreshWorkspaceContent,
    focusedWorkspace,
  ]);


  const unlinkCurrentWorkspace = useCallback(async () => {
    // Forgetting a project actually retires its authorization and editors.
    if (documentStorageIdentity && workbenchWorkspace) {
      for (const folder of workbenchWorkspace.folders) {
        await closeDocumentWorkingCopiesUnderResource(documentStorageIdentity, folder.uri);
      }
    }
    editorWorkbench.clear();
    await forgetActiveWorkspace();
    setSwitcherOpen(false);
    setBranchSwitcherOpen(false);
    setRightSidebarOpen(false);
    setSettingsDialogOpen(false);
    setPluginsDialogOpen(false);
    setCloudDialogOpen(false);
    resetDataNodeActions();
  }, [
    documentStorageIdentity,
    workbenchWorkspace,
    editorWorkbench,
    forgetActiveWorkspace,
    resetDataNodeActions,
    setBranchSwitcherOpen,
    setRightSidebarOpen,
  ]);

  const unlinkProjectFromRail = useCallback(async (folderPath: string) => {
    if (workspace?.path === folderPath) {
      await unlinkCurrentWorkspace();
      return;
    }
    await removeWorkspaceFromRecents(folderPath);
  }, [removeWorkspaceFromRecents, unlinkCurrentWorkspace, workspace?.path]);

  const toggleWorkspaceSwitcher = useCallback(() => {
    const nextOpen = !switcherOpen;
    setSwitcherOpen(nextOpen);
    setBranchSwitcherOpen(false);
  }, [setBranchSwitcherOpen, switcherOpen]);

  const closeWorkspaceSwitcher = useCallback(() => {
    setSwitcherOpen(false);
  }, []);

  const handleLocationBarNavigate = useCallback(async (displayPath: string) => {
    if (!workspace || !workbenchWorkspace) return;
    navigateDesktopView("data");
    if (!dataPort) return;
    const activeResource = resolveWorkspaceResource(activeDocumentPath ?? activeExplorerNode?.path ?? null);
    const folders = activeResource
      ? [activeResource.folder, ...workbenchWorkspace.folders.filter((folder) => folder.id !== activeResource.folder.id)]
      : [...workbenchWorkspace.folders];
    const target = folders
      .map((folder) => ({
        folder,
        entryPath: resolveDesktopShellWorkspaceEntryPath(displayPath, folder.workspace.path),
      }))
      .find((candidate) => candidate.entryPath !== undefined);
    if (!target) return;
    const targetEntryPath = target.entryPath;
    if (targetEntryPath === undefined) return;
    if (targetEntryPath === null && workbenchWorkspace.folders.length === 1) {
      setActiveExplorerNode(null);
      return;
    }

    try {
      const resourcePath = targetEntryPath === null
        ? target.folder.uri
        : createWorkspaceResourceUri(target.folder.uri, targetEntryPath);
      const node = await dataPort.resolveNode?.(resourcePath) ?? null;
      if (node) await handleActiveDataPathChange(node.path, node);
    } catch {
      // The workspace surface already owns filesystem error presentation. An
      // invalid address remains editable so the user can correct it in place.
    }
  }, [
    activeDocumentPath,
    activeExplorerNode?.path,
    dataPort,
    handleActiveDataPathChange,
    navigateDesktopView,
    resolveWorkspaceResource,
    setActiveExplorerNode,
    workbenchWorkspace,
    workspace,
  ]);

  const handleAgentOpenFile = useCallback((workspaceRootPath: string, path: string) => {
    const folder = workbenchWorkspace?.folders.find(
      (candidate) => candidate.workspace.path === workspaceRootPath,
    );
    if (!folder) return;
    const providerPath = isDataResourceUri(path)
      ? path
      : resolveAgentWorkspaceProviderPath(workspaceRootPath, path);
    if (!providerPath) return;
    const resource = qualifyDataResourcePath(folder.uri, providerPath);
    handleActiveDataPathChange(resource);
    navigateDesktopView("data");
  }, [handleActiveDataPathChange, navigateDesktopView, workbenchWorkspace?.folders]);
  const agentChatContribution = useMemo<AuxiliaryWorkbenchContribution>(() => {
    return Object.freeze({
      kind: "agent-chat",
      label: t("agent.panel.chat", { agent: t("agent.name") }),
      createLabel: t("agent.header.newChat"),
      initialSnapshot: Object.freeze({
        title: t("agent.header.newChat"),
        accessibleLabel: `${t("agent.header.newChat")} — ${t("agent.name")}`,
        detail: t("agent.name"),
        iconKey: null,
        status: "starting",
        running: false,
        resourceId: null,
      }),
      maximumItems: 8,
      minimumSize: Object.freeze({ width: 280, height: 260 }),
      creationRecipes: agentChatRuntimeVisibility.activeRecipes,
      history: Object.freeze({
        label: t("agent.history.title"),
        iconKey: null,
        renderBrowser: (context: AuxiliaryWorkbenchHistoryBrowserContext) => (
          <Suspense fallback={null}>
            <AgentChatHistoryBrowser
              {...context}
            />
          </Suspense>
        ),
      }),
      prepare: prepareAgentChatWorkbenchItem,
      discardPreparedItem: discardPreparedAgentChatWorkbenchItem,
      renderItem: (context) => (
        <Suspense fallback={null}>
          <AgentChatWorkbenchItem
            {...context}
            hiddenRuntimeIds={agentChatRuntimeVisibility.hiddenRuntimeIds}
            onOpenFile={(path) => handleAgentOpenFile(context.item.rootId, path)}
            onOpenAccount={() => openSettingsDialog("account")}
            onOpenModelConnections={() => openSettingsDialog("model-connections")}
            resolveWorkspaceReference={resolveAgentWorkspaceReference}
          />
        </Suspense>
      ),
      close: createAgentChatCloseAdapter(t, ({ item, project }) => closeAgentChatWorkbenchItem(project, item.id)),
    });
  }, [
    agentChatRuntimeVisibility,
    handleAgentOpenFile,
    openSettingsDialog,
    resolveAgentWorkspaceReference,
    t,
  ]);
  const readAuxiliaryTerminalAppearance = useCallback(() => {
    const surface = auxiliarySurfaceRef.current;
    if (!surface) throw new Error("The auxiliary appearance surface is not mounted.");
    return readTerminalAppearance(surface);
  }, []);
  const auxiliaryWorkbenchContributions = useMemo(
    () => [
      ...(desktopTerminalEnabled
        ? [createTerminalWorkbenchContribution(t, readAuxiliaryTerminalAppearance)]
        : []),
      agentChatContribution,
    ],
    [
      agentChatContribution,
      desktopTerminalEnabled,
      readAuxiliaryTerminalAppearance,
      t,
    ],
  );
  const [projectSessions] = useState(() => new ProjectSessionManager());
  useEffect(() => {
    const client = getProjectSessionClient();
    return client ? projectSessions.connect(client) : undefined;
  }, [projectSessions]);
  const projectWorkbench = useProjectSession(
    projectSessions,
    (focusedWorkspace ?? workspace)?.path ?? null,
  );
  const pendingAgentStart = useWindowProject((project) => project.pendingAgentStart);
  useEffect(() => {
    if (
      !pendingAgentStart
      || !projectWorkbench
      || projectWorkbench.context.rootPath !== pendingAgentStart.rootPath
      || workspace?.path !== pendingAgentStart.rootPath
    ) {
      return;
    }
    const start = consumePendingAgentStart(pendingAgentStart.rootPath);
    if (!start) return;
    setAgentPreferredRuntime(start.runtimeId);
    setRightSidebarSurface("chat");
    setRightSidebarOpen(true);
    setSwitcherOpen(false);
    projectWorkbench.configure(auxiliaryWorkbenchContributions);
    const recipe = agentChatRuntimeVisibility.activeRecipes.find((entry) => entry.id === start.runtimeId)
      ?? AGENT_CHAT_CREATION_RECIPES.find((entry) => entry.id === start.runtimeId)
      ?? null;
    void projectWorkbench.create("agent-chat", null, recipe, null, null, {
      initialPrompt: start.prompt,
    });
  }, [
    agentChatRuntimeVisibility.activeRecipes,
    auxiliaryWorkbenchContributions,
    pendingAgentStart,
    projectWorkbench,
    setAgentPreferredRuntime,
    setRightSidebarOpen,
    setRightSidebarSurface,
    workspace?.path,
  ]);
  const handleOpenGitHistory = gitPresentation.openHistory;
  const handleBackToGitChanges = gitPresentation.backToChanges;
  const gitTitlebarStatus = getGitTitlebarStatus(activeGitStatus);
  const headerCoachmarks = useHeaderCoachmarks({
    agentOpen: agentSidebarOpen,
    alwaysShow: enableAlwaysShowOnboardingCoachmarks,
    changesOpen: gitPresentation.open,
    localChangeCount: activeGitStatus?.isRepo ? gitTitlebarStatus.localChanges : null,
    workspaceEntryId: workspaceEntryIntent?.id ?? null,
    workspaceScopeId: focusedWorkspace?.id ?? null,
  });
  const handleToggleGitChanges = gitPresentation.toggle;
  const handleOpenGitWorkingFile = useCallback((path: string) => {
    const rootUri = focusedWorkspaceFolder?.uri;
    if (!rootUri) return;
    void handleActiveDataPathChange(qualifyDataResourcePath(rootUri, path));
  }, [focusedWorkspaceFolder?.uri, handleActiveDataPathChange]);
  const handleToggleAgentWorkbench = useCallback(() => {
    if (!localRightSidebarActive) return;
    if (agentSidebarOpen) {
      setRightSidebarOpen(false);
      return;
    }
    setRightSidebarSurface("chat");
    setRightSidebarOpen(true);
    setSwitcherOpen(false);
  }, [
    agentSidebarOpen,
    localRightSidebarActive,
    setRightSidebarOpen,
    setRightSidebarSurface,
  ]);
  const projectRailLayout = {
    leadingRailWidth: projectSwitcherExpandedWidth,
    leadingRailMinWidth: MIN_PROJECT_SWITCHER_EXPANDED_WIDTH,
    leadingRailMaxWidth: MAX_PROJECT_SWITCHER_EXPANDED_WIDTH,
    leadingRailCollapsed: !projectSwitcherExpanded,
    leadingRailCollapsedWidth: projectSwitcherCompactWidth,
    leadingRailCollapseThreshold: MIN_PROJECT_SWITCHER_EXPANDED_WIDTH / 2,
    resizableLeadingRail: true,
    onLeadingRailCollapsedChange: setProjectSwitcherCollapsed,
    onLeadingRailWidthChange: setProjectSwitcherWidth,
  };
  const {
    dismissProjectOpenFailure, homepageCloudController, openDroppedProject, openProjectLauncher,
    projectNavigation, projectOpenFailure, selectCloudProject, selectHostFolder, selectProject,
  } = useWindowProjectNavigation({
    accountCloud, activeCloudSession, cloudSessionRestoring, cancelAccountCloudOpen, cancelProjectNavigationRef, cloudEnabled,
    cloudHeaderActive, drainWorkspaceNavigation, initialCloudProject, lastProjectViewRef,
    navigateDesktopView, openDroppedWorkspace, openLocalWorkspace, openWorkspacePath, projectEntryFlow,
    restoringWorkspace, selectCloudProjectRef, setSwitcherOpen, t,
  });
  const homepageFolderSharing = useHomepageFolderSharing({
    enabled: hostDevicesEnabled && Boolean(window.puppyoneDesktop && desktopCloudApiBaseUrl),
    session: activeCloudSession, apiBase: desktopCloudApiBaseUrl,
    workspacePath: cloudWorkspaceActive || shownHostFolder || projectNavigation.pending ? null : workspace?.path ?? null,
    workspaceName: workspace?.name ?? "", openProject: selectProject, returnHome: goToHomepage,
  });
  // An empty Cloud project in the chosen space, opened at once like any other Cloud project.
  const createCloudProjectInSpace = useCallback(async (spaceId: string, name: string, operationId: string) => {
    if (!activeCloudSession || !desktopCloudApiBaseUrl) throw new Error(t("cloud.auth.signInRequired"));
    const project = await createCloudProject(activeCloudSession, { name, org_id: spaceId }, operationId, desktopCloudApiBaseUrl);
    projectCatalog.refresh();
    void selectCloudProject(project.id);
  }, [activeCloudSession, desktopCloudApiBaseUrl, projectCatalog, selectCloudProject, t]);
  const publishToCloudSpace = useCloudSpacePublishIntent({ authority: cloudSpaces.authority,
    workspacePath: workspace?.path ?? null, openProject: selectProject,
    onReady: (target) => { openCloudPublish(); setCloudPublishTarget(target); },
  });
  useEffect(() => {
    if (cloudPublishTarget && (cloudPublishTarget.authority !== cloudSpaces.authority || cloudPublishTarget.path !== workspace?.path)) {
      setCloudPublishTarget(null);
      setCloudDialogOpen(false);
    }
  }, [cloudPublishTarget, cloudSpaces.authority, workspace?.path]);
  const renderProjectRail = (activeWorkspace: Workspace, expanded: boolean, activeCloudProjectId?: string | null) => (
    <ProjectSwitcherRail
      activeView={activeView}
      activeWorkspace={activeWorkspace}
      activeCloudProjectId={activeCloudProjectId}
      pendingProject={projectNavigation.pending}
      expanded={expanded}
      recentWorkspaces={recentWorkspaceItems}
      projectItems={projectCatalog.items}
      onAddProject={workspace && multiRootWorkspacesEnabled ? () => void addProject() : undefined}
      onCreateNew={openProjectLauncher}
      pluginsOpen={pluginsDialogOpen}
      onOpenPlugins={enableViewerPlugins && sidebarFooterVisible ? openPluginsDialog : undefined}
      settingsOpen={settingsDialogOpen}
      onOpenSettings={sidebarFooterVisible ? openSettingsDialog : undefined}
      onRenameProject={renameProject}
      onSelectProject={selectProject}
      onSelectCloudProject={selectCloudProject}
      onUnlinkProject={unlinkProjectFromRail}
      utilitySlot={sidebarFooterVisible ? <DesktopHelpLauncher appearance={surfaceAppearance} /> : undefined}
    />
  );
  const hostedWorkspace = nativeCloudWorkbench.service?.workspace;
  // Where in the Cloud the open project is, for the Header: the organization that holds it.
  const activeCloudProjectId = !cloudWorkspaceActive ? null
    : getResolvedCloudProjectId(accountCloud.context) ?? hostedWorkspace?.projectId ?? null;
  const openCloudOrganizationName = useCloudOrganizationName({
    session: activeCloudSession, apiBaseUrl: desktopCloudApiBaseUrl,
    organizationId: activeCloudProjectId
      ? projectCatalog.items.find((item) => item.cloudProjectId === activeCloudProjectId)?.cloudOrganizationId : null,
  });
  // The Header's place: the Space that holds the open Cloud project, once both are known.
  const openProjectSpace = resolveProjectSpace({ spaces: cloudSpaces.spaces,
    projectId: activeCloudProjectId, items: projectCatalog.items });
  const openProjectSpaceId = openProjectSpace?.id ?? null;
  const retainedCloudActivePath = cloudWorkspaceActive && nativeCloudWorkbench.service
    ? nativeCloudWorkbench.service.resolveResource(
        nativeCloudWorkbench.editorWorkbench.activePath ?? nativeCloudWorkbench.activeNode?.path ?? null,
      )?.providerPath ?? null
    : null;
  const retainedCloudPresence = useCloudWorkspacePresence({
    projectId: activeCloudProjectId,
    orgId: openProjectSpaceId,
    activePath: retainedCloudActivePath,
    session: activeCloudSession,
    apiBaseUrl: desktopCloudApiBaseUrl,
    onSessionChange: updateCloudSession,
    active: Boolean(workspace && cloudWorkspaceActive),
  });
  const retainedCloudStarMembers = useMemo(
    () => retainedCloudPresence.members.map((member) => ({ id: member.userId, here: member.here, working: member.working })),
    [retainedCloudPresence.members],
  );
  const {
    projectOpening, projectOpeningInWindow, projectOpeningSurface,
  } = useProjectOpeningSurfaces({
    accountCloud, cloudWorkspaceActive, nativeCloudWorkbench, projectCatalog, spaces: cloudSpaces.spaces, projectNavigation, restoringProject,
    projectRailLayout, railOwnsProject, renderProjectRail, surfaceAppearance, workspace,
  });
  const accountCloudSurface = !workspace ? <AccountCloudWorkspaceSurface workbench={nativeCloudWorkbench}
    opening={projectOpeningInWindow && projectOpening && cloudWorkspaceActive ? { ...projectOpeningInWindow, projectName: projectOpening.projectName } : undefined}
    agent={cloudAgent} sidebar={cloudSidebar}
    presentation={accountCloudPresentation} active={cloudWorkspaceActive} organizationName={openCloudOrganizationName}
    space={openProjectSpace} spaces={cloudSpaces.spaces}
    context={accountCloud.context} session={activeCloudSession} apiBaseUrl={desktopCloudApiBaseUrl} onSessionChange={updateCloudSession}
    appearance={surfaceAppearance} onHome={() => void goToHomepage()}
    projectItems={projectCatalog.items} pendingProject={projectNavigation.pending} onSelectProject={selectProject} onSelectCloudProject={selectCloudProject}
    projectRail={railOwnsProject && hostedWorkspace ? { ...projectRailLayout,
      renderLeadingRail: ({ expanded }) => renderProjectRail(hostedWorkspace, expanded) } : undefined}
    onCreateProject={openProjectLauncher} /> : null;
  const cloudProjectNoticeState = cloudEnabled && workspace && focusedWorkspace?.path === workspace.path
    ? resolveLocalFolderCloudNotice(projectCloudContext) : null;
  // The folder's Cloud link can be ended from here whatever state it is in,
  // except while a first publish owns it.
  const cloudLinkDisconnectable = Boolean(cloudProjectNoticeState) && !repositoryCloudInitializationPending
    && canDisconnectCloudLink(activeGitStatus);
  const openCloudLinkDisconnect = () => setDisconnectingCloudLinkPath(workspace?.path ?? null);
  const cloudProjectNoticeKey = localFolderCloudNoticeKey(focusedWorkspace?.path, cloudProjectNoticeState);
  const cloudProjectNotice = cloudProjectNoticeState && cloudProjectNoticeKey !== dismissedCloudNoticeKey
    ? <LocalFolderCloudNotice notice={cloudProjectNoticeState}
      onOpenCloudProject={(projectId) => { void selectCloudProject(projectId); }}
      onSignIn={() => { if (activeCloudSession) openSettingsDialog("account"); else openCloudWorkspace(); }}
      onDisconnect={cloudLinkDisconnectable ? openCloudLinkDisconnect : undefined}
      onRetry={revalidateRepositoryContext}
      onDismiss={() => setDismissedCloudNoticeKey(cloudProjectNoticeKey)} />
    : undefined;
  const folderRelocation = useFolderRelocation({
    onRelocated: async ({ from, path: relocatedPath }) => {
      setUnavailableHomeProjectPath(null);
      void refreshRecentWorkspaceList();
      void homepageFolderAvailability.refresh();
      if (!windowFolderPaths.includes(from)) return;
      if (windowFolderPaths.length > 1) {
        await removeProject(from);
        await addExistingProject(relocatedPath);
      } else {
        await selectProject(relocatedPath);
      }
      void refreshWindowFolderAvailability();
    },
    onShareAgain: homepageFolderSharing.request
      ? (folderPath) => { void homepageFolderSharing.request!(folderPath); }
      : undefined,
  });
  const unavailableWindowFolders = [...windowFolderAvailability.unavailable.values()];
  const folderNotices = unavailableWindowFolders.length > 0
    ? <ProjectFolderNotices statuses={unavailableWindowFolders}
      removeLabel={windowFolderPaths.length > 1 ? "project" : "list"}
      busy={folderRelocation.busy}
      onUseFound={(candidate) => { void folderRelocation.apply(candidate); }}
      onLocate={(folderPath) => { void folderRelocation.locate(folderPath); }}
      onRemove={(folderPath) => {
        if (windowFolderPaths.length > 1) { void removeProject(folderPath); return; }
        void removeWorkspaceFromRecents(folderPath).finally(() => { void goToHomepage(); });
      }}
      onRetry={() => { void refreshWindowFolderAvailability(); }} />
    : undefined;
  // Ending the link removes only the folder's Git connection; the folder is
  // then an ordinary local project that can be put in the Cloud again.
  const cloudLinkDisconnectDialog = workspace && disconnectingCloudLinkPath === workspace.path && cloudLinkDisconnectable
    ? <CloudLinkDisconnectDialog key={workspace.path}
      projectName={cloudProjectNoticeState?.kind === "linked" ? cloudProjectNoticeState.projectName : null}
      status={activeGitStatus}
      onDisconnect={async (expectedRemotes) => {
        await handleRemoveCloudRemote(expectedRemotes);
        // Settled here rather than in the dialog: the refreshed status can
        // close the dialog before its own completion runs.
        setDisconnectingCloudLinkPath(null);
        revalidateRepositoryContext();
      }}
      onCancel={() => setDisconnectingCloudLinkPath(null)}
      onDone={() => setDisconnectingCloudLinkPath(null)} />
    : null;
  const settingsWorkspace = focusedWorkspace ?? workspace ?? null;
  const hasProjects = Boolean(workspace || initialCloudProject || recentWorkspaceItems.length || workspaces.length);
  const firstRunSignIn = useFirstRunSignIn({
    available: cloudEnabled && Boolean(desktopCloudApiBaseUrl),
    restoring: cloudSessionRestoring || restoringWorkspace,
    signedIn: Boolean(activeCloudSession),
    hasProjects,
  });
  const homepageReady = useHomepageFirstPaint({
    restoring: restoringWorkspace,
    settled: recentWorkspacesSettled && !cloudSessionRestoring && projectCatalog.settled,
    account: projectCatalog.account,
    accountRestoring: cloudSessionRestoring,
  });
  // Someone who installed from a store page arrives with its link copied, and
  // nothing of their own yet. Anyone with a project is past that moment.
  const offerCopiedTemplate = homepageReady && !hasProjects && !cloudWorkspaceActive && projectCatalog.items.length === 0;
  useHostFolderRestore({ enabled: hostDevicesEnabled, session: activeCloudSession, apiBase: desktopCloudApiBaseUrl,
    restoring: restoringWorkspace || cloudSessionRestoring || !homepageReady, open: selectHostFolder });
  const hostFolderPlace = useHostFolderPlace({
    enabled: hostDevicesEnabled && Boolean(window.puppyoneDesktop && desktopCloudApiBaseUrl) && !cloudWorkspaceActive,
    session: activeCloudSession, rootPath: workspace?.path, recordedFolderId: workspace?.hostFolderId,
    name: workspace?.name ?? "" });
  const settingsOverlay = <DesktopOverlayPortal appearance={surfaceAppearance}>
    {settingsDialogOpen && (
      <SettingsDialog
        workspace={settingsWorkspace}
        activeSection={activeSettingsSection}
        onSelectSection={setActiveSettingsSection}
        onOpenImport={() => {
          setSettingsDialogOpen(false);
          projectEntryFlow.openImport();
        }}
        subThemeCatalog={subThemeCatalog}
        onFilesVisibilityChange={refreshWorkspaceContent}
        git={{
          status: activeGitStatus,
          loading: gitStatusLoading,
          error: gitStatusError,
          refresh: refreshGitStatus,
        }}
        cloud={{
          enabled: cloudEnabled,
          space: settingsSpace,
          spaceId: settingsSpace?.id,
          spaceName: settingsSpace ? spaceDisplayName(settingsSpace, t("settings.space.personal")) : null,
          onSpaceChange: cloudSpaces.refresh,
          focusSpaceInvite,
          session: cloudSession,
          sessionRestoring: cloudSessionRestoring,
          apiBaseUrl: desktopCloudApiBaseUrl,
          onSessionChange: handleCloudSessionChange,
        }}
        workspaceConfig={{
          value: puppyoneConfig,
          loading: puppyoneConfigLoading,
          saving: puppyoneConfigSaving,
          error: puppyoneConfigError,
          change: handlePuppyoneConfigChange,
          unlink: unlinkCurrentWorkspace,
        }}
        updates={{
          state: desktopUpdates.state,
          check: desktopUpdates.checkForUpdates,
          install: desktopUpdates.updateNow,
          automaticDownloadPreferenceAvailable:
            desktopUpdates.automaticDownloadPreferenceAvailable,
          automaticDownloadPreferenceSaving:
            desktopUpdates.automaticDownloadPreferenceSaving,
          automaticDownloadPreferenceError:
            desktopUpdates.automaticDownloadPreferenceError,
          setAutomaticallyDownloadUpdates:
            desktopUpdates.setAutomaticallyDownloadUpdates,
        }}
        onClose={closeSettingsDialog}
      />
    )}
    {creatingSpace && activeCloudSession && desktopCloudApiBaseUrl && <CreateTeamDialog
      key={`${activeCloudSession.user_id}:${activeCloudSession.session_generation}`}
      session={activeCloudSession} apiBaseUrl={desktopCloudApiBaseUrl} onSessionChange={updateCloudSession}
      onClose={() => setCreatingSpace(false)} onCreated={(space) => {
        setCreatingSpace(false); cloudSpaces.refresh(); openSpaceSettings(space.id, true);
      }} />}
  </DesktopOverlayPortal>;
  const projectNavigationOverlay = <DesktopOverlayPortal appearance={surfaceAppearance}>
    {projectOpenFailure && <ProjectNavigationFailure message={projectOpenFailure.message} diagnostic={projectOpenFailure.diagnostic}
      title={projectOpenFailure.target.kind === "cloud" ? t("cloud.opening.failedTitle") : undefined}
      onClose={dismissProjectOpenFailure}
      action={projectOpenFailure.recovery === "account" ? { label: t("settings.sidebar.account"),
        onClick: () => { dismissProjectOpenFailure(); openSettingsDialog("account"); } } : undefined}
      onRetry={projectOpenFailure.recovery === "retry" ? () => { dismissProjectOpenFailure(); void projectNavigation.select(projectOpenFailure.target); } : undefined} />}
  </DesktopOverlayPortal>;
  const projectEntryOverlay = <DesktopOverlayPortal appearance={surfaceAppearance}>
    <ProjectEntryFlow
      controller={projectEntryFlow}
      onDefaultLocation={defaultProjectLocation}
      onChooseLocation={chooseProjectLocation}
      onCreateProject={createProject}
      cloudSpaces={activeCloudSession ? cloudSpaces.spaces : undefined}
      onCreateCloudProject={createCloudProjectInSpace}
      onShareWithMyDevices={homepageFolderSharing.request
        ? (path) => homepageFolderSharing.request!(path, { opened: true }) : undefined}
      onAgentProjectStarted={setPendingAgentStart}
      onImportSource={importSource}
      onConnectSource={connectImportSource}
      onListResources={listImportResources}
      onListAppFolders={listAppFolders}
      onAddAppFolders={addAppFolders}
      onCancelImport={cancelImportSource}
      onImportProgress={onImportSourceProgress}
      onOpenFolder={() => void openFolder()}
      projectIsOpen={Boolean(workspace) || cloudWorkspaceActive}
      offerCopiedTemplate={offerCopiedTemplate}
    />
  </DesktopOverlayPortal>;
  const homepageHidden = cloudWorkspaceActive || Boolean(projectOpeningSurface);
  // Every place is shown on Home, at its own projects.
  const showHomepagePlace = (place: string) => {
    setHomepagePlaceFocus({ place, nonce: Date.now() });
    if (workspace || cloudWorkspaceActive || shownHostFolder) void goToHomepage();
  };
  const windowAccount = accountAvailable && !cloudSessionRestoring ? {
    session: activeCloudSession,
    apiBaseUrl: desktopCloudApiBaseUrl,
    onOpenAccount: () => openSettingsDialog("account"),
    onOpenSettings: () => openSettingsDialog("general"),
    onCreateSpace: cloudEnabled && activeCloudSession && desktopCloudApiBaseUrl ? () => setCreatingSpace(true) : undefined,
  } : null;
  const windowNavigation: WindowNavigation = {
    account: windowAccount,
    spaces: cloudSpaces.spaces,
    onShowPlace: showHomepagePlace,
    onOpenSpaceSettings: cloudEnabled && activeCloudSession ? (spaceId) => openSpaceSettings(spaceId) : undefined,
    trailing: windowAccount && !windowAccount.session
      ? <div className="desktop-titlebar-account" data-window-no-drag="true">
        <HeaderSignInButton apiBaseUrl={windowAccount.apiBaseUrl} />
      </div>
      : null,
  };
  const themeRuntime = (content: ReactNode) => (
    <WindowNavigationProvider value={windowNavigation}><SurfaceAppearanceProvider value={surfaceAppearance}>
      <div
        className={`desktop-theme-bootstrap-surface ${resolvedTheme === "dark" ? "dark" : ""}`}
        {...surfaceAppearance.rootProps}
      >
        {/* A project on its way only covers the Homepage, which has to be there if the
            open fails. Once a Cloud project is in, the visit is over, as it is for a local
            one, so that nothing the page held outlives it. */}
        <div hidden={homepageHidden} style={{ display: homepageHidden ? "none" : "contents" }}>
          {!cloudWorkspaceActive && content}
        </div>
        {accountCloudSurface}
        {projectOpeningSurface}
        {projectNavigationOverlay}
        {projectEntryOverlay}
        {settingsOverlay}
      </div>
    </SurfaceAppearanceProvider></WindowNavigationProvider>
  );

  if (!workspace && (!homepageReady || firstRunSignIn.pending)) {
    return themeRuntime(
      <RestoringWorkspaceScreen
        appearance={surfaceAppearance}
      />,
    );
  }

  // Another computer's folder covers the window; this window's own folders stay
  // open behind it and return when it closes.
  if (hostDevicesEnabled && shownHostFolder && activeCloudSession && desktopCloudApiBaseUrl
    && shownHostFolder.ref.accountId === activeCloudSession.user_id) return themeRuntime(
    <DeviceFolderWorkbenchSurface key={shownHostFolder.ref.folderId} selection={shownHostFolder} session={activeCloudSession}
      apiBase={desktopCloudApiBaseUrl} appearance={surfaceAppearance} onOpenSettings={() => openSettingsDialog()} onClose={() => {
        closeHostFolder();
        void goToHomepage();
      }} projectItems={projectCatalog.items} onSelectProject={selectProject}
      onSelectCloudProject={selectCloudProject} onCreateProject={openProjectLauncher} />,
  );

  if (!workspace) {
    if (firstRunSignIn.required) return themeRuntime(
      <FirstRunSignInScreen appearance={surfaceAppearance} apiBaseUrl={desktopCloudApiBaseUrl}
        onContinueLocally={firstRunSignIn.complete} />,
    );
    const unavailableHomeProject = unavailableHomeProjectPath
      ? homepageFolderAvailability.unavailable.get(unavailableHomeProjectPath) ?? null : null;
    const removeUnavailableHomeProject = (folderPath: string) => {
      setUnavailableHomeProjectPath(null);
      void removeWorkspaceFromRecents(folderPath);
    };
    const unavailableHomeProjectDialog = unavailableHomeProject
      ? <UnavailableProjectDialog status={unavailableHomeProject} busy={folderRelocation.busy} error={folderRelocation.error}
        onUseFound={(candidate) => { void folderRelocation.apply(candidate); }}
        onLocate={(folderPath) => { void folderRelocation.locate(folderPath); }}
        onRemove={removeUnavailableHomeProject}
        onClose={() => setUnavailableHomeProjectPath(null)} />
      : null;
    return themeRuntime(<>
      {unavailableHomeProjectDialog}
      {folderRelocation.dialog}
      <MinimalOnboarding key={cloudSpaces.authority ?? "local"}
        focusPlace={homepagePlaceFocus}
        unavailableProjects={unavailableHomeProjects}
        onOpenUnavailableProject={(folderPath) => {
          setUnavailableHomeProjectPath(folderPath);
          void homepageFolderAvailability.refresh();
        }}
        projectEntryController={projectEntryFlow}
        canCreateProject
        canImport
        onChooseWorkspace={openFolder}
        onOpenDroppedWorkspace={openDroppedProject}
        onOpenWorkspacePath={selectProject}
        onRemoveProject={removeWorkspaceFromRecents}
        onRenameProject={renameProject}
        onRenameCloudProject={projectCatalog.renameProject}
        onDeleteCloudProject={projectCatalog.deleteProject}
        projectItems={projectCatalog.items}
        cloudSpaces={cloudSpaces.spaces}
        cloudSpacesStatus={cloudSpaces.status}
        onRetryCloudSpaces={cloudSpaces.refresh}
        onManageSpace={activeCloudSession ? (spaceId) => openSpaceSettings(spaceId) : undefined}
        onPublishToSpace={publishToCloudSpace}
        onShareLocalFolder={homepageFolderSharing.request}
        listHeld={homepageListHeld}
        onOpenCloudProject={selectCloudProject}
        cloudOpening={accountCloud.opening}
        cloudSession={cloudEnabled ? activeCloudSession : null}
        cloudApiBaseUrl={cloudEnabled ? desktopCloudApiBaseUrl : null}
        onOpenAgentSettings={() => openSettingsDialog("local-agents")}
        projectGroups={hostDevicesEnabled && window.puppyoneDesktop && activeCloudSession && desktopCloudApiBaseUrl
          ? (base) => <HomepageComputers key={`${activeCloudSession.user_id}:${activeCloudSession.session_generation}`}
              session={activeCloudSession} apiBase={desktopCloudApiBaseUrl} base={base}
              onOpen={(selection) => void selectHostFolder(selection)} /> : undefined}
        cloudAccountStatus={cloudEnabled ? <HomepageCloudStatus status={projectCatalog.status} restoring={cloudSessionRestoring} empty={projectCatalog.items.length === 0}
          session={activeCloudSession} onOpenAccount={() => openSettingsDialog("account")}
          apiBaseUrl={desktopCloudApiBaseUrl} controller={homepageCloudController} onRetry={projectCatalog.refresh} /> : undefined}
        initialError={restoreWorkspaceError}
        appearance={surfaceAppearance}
      />
    </>);
  }

  const gitChangesView = (
    <GitChangesSidebar
      repository={{
        status: activeGitStatus,
        puppyoneConfig,
      }}
      view={{
        selectedWorkingFile: selectedGitWorkingFile,
        operationLoading: gitOperationLoading,
        operationError: null,
        loading: gitStatusLoading,
        error: gitStatusError,
      }}
      actions={{
        initialize: handleInitializeGitRepository,
        selectWorkingFile: selectGitWorkingFile,
        stagePaths: handleStageGitPaths,
        stageAll: handleStageAllGitChanges,
        unstagePaths: handleUnstageGitPaths,
        discardPaths: handleDiscardGitPaths,
        stageAndCommit: handleStageAndCommitGit,
        commit: handleCommitGit,
        commitAndPush: handleCommitAndPushGit,
        continueOperation: handleContinueGitOperation,
        abortOperation: handleAbortGitOperation,
        pull: handlePullGit,
        push: handlePushGit,
        publish: handlePublishGitBranch,
      }}
      workingFileDiff={gitWorkingFileDiff}
      workingFileDiffLoading={gitWorkingFileDiffLoading}
      workingFileDiffError={gitWorkingFileDiffError}
      onOpenFile={handleOpenGitWorkingFile}
      onOpenHistory={handleOpenGitHistory}
      cloudBackup={{
        loading: cloudBackupLoading || pendingCloudBackupSetup,
        error: null,
        enabled: cloudEnabled,
        start: handleStartPuppyoneBackup,
      }}
    />
  );
  const gitHistoryView = (
    <GitHistorySidebar
      status={activeGitStatus}
      statusLoading={gitStatusLoading}
      statusError={gitStatusError}
      selectedCommitId={selectedGitCommitId}
      commitDetail={gitCommitDetail}
      commitDetailLoading={gitCommitDetailLoading}
      commitDetailError={gitCommitDetailError}
      historyLoading={gitHistoryLoading}
      initializing={gitOperationLoading === "init"}
      onInitialize={handleInitializeGitRepository}
      onSelectCommit={selectGitCommit}
      onBack={handleBackToGitChanges}
    />
  );
  const chromeActionProps = {
    desktopUpdateState: desktopUpdates.state,
    terminalSidebarOpen: agentSidebarOpen,
    terminalToolEnabled: !cloudHeaderActive,
    gitChangesAvailable: Boolean(focusedWorkspace) && !cloudHeaderActive,
    gitChangesOpen: gitPresentation.open,
    // The Header states this device's own work; the receipt for changes made
    // elsewhere belongs to the sidebar on the project reach path.
    gitChangesStatus: projectReachEnabled ? reachHeaderChangesStatus(gitTitlebarStatus) : gitTitlebarStatus,
    activeCoachmark: headerCoachmarks.active,
    onAcknowledgeCoachmark: headerCoachmarks.acknowledge,
    onUpdateNow: () => void desktopUpdates.updateNow(),
    onToggleTerminal: handleToggleAgentWorkbench,
    onToggleGitChanges: handleToggleGitChanges,
  };
  // The Header states the Project only while it is the Project switcher. With
  // the rail on, the name and the place are in the rail's rows, and repeating
  // them here would give the window two places to read the same fact from.
  const headerWorkspace = cloudWorkspaceActive && hostedWorkspace ? hostedWorkspace : workspace;
  // Where the open folder is: its Space, or this computer with its Cloud link.
  const placeMenu = {
    menu: resolveProjectPlaceMenu({
      cloudEnabled,
      place: workspaceLocation,
      address: workspaceLocation === "cloud" ? cloudProjectAddress(openCloudOrganizationName) : localProjectAddress(workspace?.path),
      space: workspaceLocation === "cloud" ? openProjectSpace : null,
      notice: cloudProjectNoticeState,
      disconnectable: cloudLinkDisconnectable,
    }),
  };
  // The rail names the project; the Header keeps its place, the way to Home and the account.
  const titlebarContext = (
    <DesktopTitlebarContext
      projectHidden={railOwnsProject}
      titlebarLabel={projectOpening?.projectName ?? headerWorkspace.name}
      placeMenu={projectOpening ? null : placeMenu}
      locationActivity={cloudEnabled && !projectOpening
        ? <CloudPublishHeaderStatus status={cloudPublishHeader.status} onOpen={reopenCloudPublish} />
        : undefined}
      workspace={headerWorkspace}
      workspaceFolders={workbenchWorkspace?.folders ?? []}
      multiRootWorkspacesEnabled={multiRootWorkspacesEnabled}
      availableProjects={recentWorkspaceItems.map((item) => item.workspace)}
      projectItems={projectCatalog.items}
      spaces={cloudSpaces.spaces}
      pendingProject={projectNavigation.pending}
      open={switcherOpen}
      refObject={switcherRef}
      onOpenFolder={() => void addProject()}
      onAddExistingProject={(folderPath) => void addExistingProject(folderPath)}
      onClose={closeWorkspaceSwitcher}
      onToggle={toggleWorkspaceSwitcher}
      onHome={() => void goToHomepage()}
      onCreateProject={openProjectLauncher}
      onSelectProject={selectProject}
      onSelectCloudProject={selectCloudProject}
    />
  );

  const locationBarVisible = resolvedAppearance.composition.locationBar === "workspace-path-v1";
  const locationResource = resolveWorkspaceResource(activeDocumentPath ?? activeExplorerNode?.path ?? null);
  const locationBarPath = resolveDesktopShellLocationPath({
    // The address bar describes the content surface. Keep the active editor
    // authoritative even if explorer selection state is briefly catching up.
    activePath: locationResource?.providerPath ?? null,
    dataViewActive: activeView === "data",
    workspacePath: locationResource?.folder.workspace.path ?? workspace.path,
  });
  const retainedCloudLivery = cloudHeaderActive
    ? resolveSpaceLivery(openProjectSpace ?? { id: activeCloudProjectId ?? "cloud" })
    : null;
  const retainedCloudSpaceDisplayName = openProjectSpace
    ? spaceDisplayName(openProjectSpace, t("settings.space.personal"))
    : openCloudOrganizationName ?? null;
  const titlebarActions = (
    <>
      {cloudHeaderActive && <CloudWorkspaceMemberPeople
        members={retainedCloudPresence.members}
        spaceName={retainedCloudSpaceDisplayName}
      />}
      {cloudHeaderActive && <CloudWorkspaceHeaderTools context={cloudWorkspaceActive ? accountCloud.context : null}
        session={activeCloudSession} apiBaseUrl={desktopCloudApiBaseUrl} onSessionChange={updateCloudSession}
        agentOpen={cloudAgent.open} onToggleAgent={cloudWorkspaceActive ? cloudSidebar.toggleAgent : undefined}
        onOpenHistory={cloudWorkspaceActive && cloudSidebar.historyAvailable ? cloudSidebar.openHistory : undefined}
        renderPeople={people => <CloudWorkspaceAgentPeople {...people} />}
        renderAgentMark={agent => <CloudWorkspaceAgentMark {...agent} />} />}
      {hostFolderPlace.dialog}
      {homepageFolderSharing.dialog}
      {folderRelocation.dialog}
      <DesktopTitlebarActions {...chromeActionProps} />
    </>
  );
  const renderCloudSidebar = (active: boolean) => <CloudWorkspaceSidebar sidebar={cloudSidebar}
    agent={cloudAgent} context={accountCloud.context} session={activeCloudSession} apiBaseUrl={desktopCloudApiBaseUrl}
    active={active} title={nativeCloudWorkbench.service?.workspace.name ?? ""}
    revisionKey={nativeCloudWorkbench.contentSettledKey} onSessionChange={updateCloudSession}
    workbenchPanel={AuxiliaryWorkbenchPanel} />;
  const editorTabsInHeaderEnabled = enableEditorTabsInHeader;
  const titlebarEditorTabs = editorTabsInHeaderEnabled ? (
    <EditorHeaderTabs
      activeEditorId={editorWorkbench.activeEditorId}
      editors={editorWorkbench.state.editors}
      storageIdentity={documentStorageIdentity}
      onActivate={handleEditorTabActivate}
      onClose={handleEditorClose}
      onCreate={(anchor) => openCreateEntryMenu(null, anchor)}
      onMove={editorWorkbench.moveTab}
    />
  ) : undefined;
  const feedbackLauncher = (
    <DesktopHelpLauncher
      appearance={surfaceAppearance}
    />
  );
  return (
    <WindowNavigationProvider value={windowNavigation}><SurfaceAppearanceProvider value={surfaceAppearance}>
        <ProjectWindow
          location={workspaceLocation}
          appearance={surfaceAppearance}
          opening={projectOpeningInWindow}
          titlebarLivery={retainedCloudLivery ? (
            <LiveryBanner
              family={retainedCloudLivery.family}
              seed={retainedCloudLivery.seed}
              members={retainedCloudStarMembers}
              activityBuckets={retainedCloudPresence.activityBuckets}
            />
          ) : undefined}
          titlebarLiveryActive={Boolean(retainedCloudLivery)}
          titlebarLiveryAccent={retainedCloudLivery ? resolveLiveryAccent(retainedCloudLivery.family, retainedCloudLivery.seed) : undefined}
          renderLeadingRail={railOwnsProject ? ({ expanded }) => renderProjectRail(workspace, expanded,
            cloudWorkspaceActive && accountCloud.context.status === "resolved" ? accountCloud.context.projectId : undefined) : undefined}
          {...projectRailLayout}
          leftSidebarPresent={Boolean(dataPort)}
          titlebarSidebarSlot={titlebarContext}
          titlebarActions={titlebarActions}
          titlebarTabs={cloudWorkspaceActive
            ? editorTabsInHeaderEnabled && accountCloudPresentation.titlebarTabs
            : titlebarEditorTabs}
          alignTitlebarTabsToExplorer={editorTabsInHeaderEnabled}
          titlebarTabsHostRef={enableWorkbenchTabsInHeader && !editorTabsInHeaderEnabled
            ? setTitlebarTabHost
            : undefined}
          locationBar={cloudWorkspaceActive ? accountCloudPresentation.locationBar : locationBarVisible && (
            <DesktopShellLocationBar
              path={locationBarPath}
              onNavigate={handleLocationBarNavigate}
            />
          )}
          rightSidebarOpen={cloudWorkspaceActive ? cloudSidebar.open : rightSidebarContentVisible}
          resizableRightSidebar
          rightSidebarWidth={rightSidebarWidth}
          onRightSidebarOpenChange={cloudWorkspaceActive ? cloudSidebar.setOpen : handleLocalRightSidebarOpenChange}
          onRightSidebarWidthChange={setRightSidebarWidth}
          rightSidebar={(presentation) => (
            <div ref={auxiliarySurfaceRef} className="desktop-right-sidebar-stack">
              <div className={`desktop-right-sidebar-surface ${cloudWorkspaceActive ? "is-active" : ""}`}
                aria-hidden={!cloudWorkspaceActive}>
                {renderCloudSidebar(presentation.contentVisible && cloudWorkspaceActive)}
              </div>
              <div
                className={`desktop-right-sidebar-surface ${localRightSidebarActive && rightSidebarSurface === "chat" ? "is-active" : ""}`}
                aria-hidden={!localRightSidebarActive || rightSidebarSurface !== "chat"}
              >
                {projectWorkbench && <AuxiliaryWorkbenchPanel
                  key={projectWorkbench.context.generation}
                  store={projectWorkbench}
                  active={presentation.contentVisible && localRightSidebarActive && rightSidebarSurface === "chat"}
                  titlebarTabHost={enableWorkbenchTabsInHeader && !editorTabsInHeaderEnabled
                    ? titlebarTabHost
                    : null}
                  onReveal={() => {
                    if (!localRightSidebarActive) return;
                    setRightSidebarSurface("chat");
                    setRightSidebarOpen(true);
                  }}
                  contributions={auxiliaryWorkbenchContributions}
                  onRetryProjectClose={() => {
                    const folder = workbenchWorkspace?.folders.find((entry) => entry.workspace.path === projectWorkbench.context.rootPath);
                    if (folder) void handleRemoveProject(folder);
                  }}
                  renderLauncher={(context) => <AuxiliaryWorkbenchLauncher {...context} store={projectWorkbench} contributions={auxiliaryWorkbenchContributions} />}
                />}
              </div>
              <div
                className={`desktop-right-sidebar-surface ${localRightSidebarActive && rightSidebarSurface === "changes" ? "is-active" : ""}`}
                aria-hidden={!localRightSidebarActive || rightSidebarSurface !== "changes"}
              >
                {gitChangesView}
              </div>
              <div
                className={`desktop-right-sidebar-surface ${localRightSidebarActive && rightSidebarSurface === "history" ? "is-active" : ""}`}
                aria-hidden={!localRightSidebarActive || rightSidebarSurface !== "history"}
              >
                {gitHistoryView}
              </div>
            </div>
          )}
        >
          <DesktopWorkspaceLocationSurface location={workspaceLocation}
            local={<>
          <DesktopWorkspaceContent
            workspaceEntering={Boolean(workspaceEntryIntent)}
            activeAiEditRequest={activeAiEditRequest}
            activeDocumentPath={activeDocumentPath}
            activeExplorerPath={activeExplorerPath}
            activeView={activeView}
            cloud={{
              projectContext: projectCloudContext,
              backupLoading: cloudBackupLoading,
              backupPending: pendingCloudBackupSetup,
              publishError: cloudPublishError,
              publishNotice: cloudPublishNotice,
              publishProgress: cloudPublishProgress,
              publishState: cloudPublishState,
              publishStateLoading: cloudPublishStateLoading,
              publishOrganizationId: cloudPublishTarget?.authority === cloudSpaces.authority
                && cloudPublishTarget.path === workspace.path ? cloudPublishTarget.organizationId : undefined,
              cloudApiBaseUrl: desktopCloudApiBaseUrl,
              storedCloudSession: cloudSession,
              enabled: cloudEnabled,
              sessionRestoring: cloudSessionRestoring,
              onCloudSessionChange: handleCloudSessionChange,
              onAbandonPuppyoneBackup: handleAbandonPuppyoneBackup,
              onOpenGitSettings: () => {
                openSettingsDialog("git");
              },
              onOpenCloudProject: (projectId: string) => { void selectCloudProject(projectId); },
              onStartPuppyoneBackup: handleStartPuppyoneBackup,
            }}
            cloudOpen={cloudDialogOpen}
            dataPort={dataPort}
            editorWorkbench={editorWorkbench}
            externalOpen={externalFileOpen}
            desktopUpdates={desktopUpdates}
            git={git}
            onActiveDataNodeChange={handleActiveDataNodeChange}
            onActiveDataPathChange={handleActiveDataPathChange}
            onResourceMove={handleResourceMoved}
            onRemoveProject={handleRemoveProject}
            openCreateEntryParentPath={createEntryDraft
              && createEntryDraft.anchor.placement !== "auto-end"
              ? createEntryDraft.parentPath
              : undefined}
            openNodeActionPath={nodeActionMenu?.mode === "actions"
              ? nodeActionMenu.launcherPath ?? nodeActionMenu.node.path
              : null}
            onCreateEntryMenu={openCreateEntryMenu}
            onDismissCreateEntryMenu={() => setCreateEntryDraft(null)}
            fileClipboardController={fileClipboardController}
            onFilesVisibilityChange={refreshWorkspaceContent}
            onNavigate={navigateDesktopView}
            onCloseCloud={closeCloudDialog}
            onClosePlugins={closePluginsDialog}
            onOpenGitChanges={handleToggleGitChanges}
            onOpenImport={projectEntryFlow.openImport}
            onOpenPlugins={openPluginsDialog}
            onNodeActionMenu={openNodeActionMenu}
            onOpenSettings={openSettingsDialog}
            onPuppyoneConfigChange={handlePuppyoneConfigChange}
            onSelectSettingsSection={setActiveSettingsSection}
            onUnlinkWorkspace={unlinkCurrentWorkspace}
            puppyoneConfig={puppyoneConfig}
            puppyoneConfigError={puppyoneConfigError}
            puppyoneConfigLoading={puppyoneConfigLoading}
            puppyoneConfigSaving={puppyoneConfigSaving}
            settingsSection={activeSettingsSection}
            pluginsOpen={pluginsDialogOpen}
            settingsOpen={settingsDialogOpen}
            settingsNavigationVisible={!railOwnsProject && sidebarFooterVisible}
            workspaceNavigationVisible={!railOwnsProject && sidebarFooterVisible}
            subThemeCatalog={subThemeCatalog}
            workspace={focusedWorkspace ?? workspace}
            workspaceFolders={workbenchWorkspace?.folders ?? []}
            resolveWorkspaceResource={resolveWorkspaceResource}
            workspaceSurfaceError={restoreWorkspaceError ?? documentNavigationError ?? workspaceSurfaceError}
            cloudProjectNotice={cloudProjectNotice}
            folderNotices={folderNotices}
            workspaceKey={workspaceKey}
            workspaceRefreshToken={workspaceRefreshToken}
            workspaceAtomicRefreshToken={workspaceAtomicRefreshToken}
            sidebarCreateMenuOpen={Boolean(
              createEntryDraft
              && createEntryDraft.anchor.placement === "auto-end"
            )}
            sidebarUtility={railOwnsProject || !sidebarFooterVisible
              ? undefined
              : feedbackLauncher}
          />
            </>}
            cloud={accountCloudPresentation.content}
          />
        </ProjectWindow>
        <DesktopOverlayPortal
          appearance={surfaceAppearance}
        >
          <>
          {pendingBranchSwitch && (
            <BranchSwitchConflictDialog
              branchName={pendingBranchSwitch.branchName}
              changeCount={pendingBranchSwitch.changeCount}
              error={pendingBranchSwitch.error}
              loading={gitOperationLoading === "stash" || gitOperationLoading === "commit-switch"}
              operationLoading={gitOperationLoading}
              onCancel={() => setPendingBranchSwitch(null)}
              onStashAndSwitch={() => void handleStashAndCheckoutBranch()}
              onCommitAndSwitch={() => void handleCommitAndCheckoutBranch()}
            />
          )}
          {gitOperationError && !pendingBranchSwitch && (
            <GitOperationErrorDialog
              error={gitOperationError}
              onClose={dismissGitOperationError}
              onPull={() => {
                dismissGitOperationError();
                void handlePullGit();
              }}
            />
          )}
          {createEntryDraft && (
            <DesktopCreateEntryMenu
              draft={createEntryDraft}
              mainEntries={createNewItems.main}
              submenuItemKinds={createNewItems.submenu}
              onCancel={() => setCreateEntryDraft(null)}
              onSelectKind={(kind) => { void createEntry(kind); }}
            />
          )}
          {nodeActionMenu && (
            <DesktopNodeActionMenu
              draft={nodeActionMenu}
              showRevealInFinder
              showOpenInDefaultApp
              canPaste={nodeActionMenu.node.type === "folder" && fileClipboardController.canPasteInto(nodeActionMenu.node.path)}
              canCopy={fileClipboardController.canCopy}
              canCut={fileClipboardController.canCut}
              canDuplicate={fileClipboardController.canDuplicate}
              pinned={explorerPinsStore.isPinned(explorerPinsProjectKey, nodeActionMenu.node.path)}
              onTogglePin={() => {
                explorerPinsStore.toggle(explorerPinsProjectKey, nodeActionMenu.node);
                setNodeActionMenu(null);
              }}
              onChange={setNodeActionMenu}
              onCancel={() => setNodeActionMenu(null)}
              onCopyPath={copyNodePathFromMenu}
              onCopy={() => {
                fileClipboardController.copyNodes(nodeActionMenu.nodes);
                setNodeActionMenu(null);
              }}
              onCut={() => {
                fileClipboardController.cutNodes(nodeActionMenu.nodes);
                setNodeActionMenu(null);
              }}
              onPaste={() => {
                setNodeActionMenu(null);
                void fileClipboardController.pasteNodes(nodeActionMenu.node.path);
              }}
              onDuplicate={() => {
                setNodeActionMenu(null);
                void fileClipboardController.duplicateNodes(nodeActionMenu.nodes);
              }}
              onCreateInside={() => openCreateEntryMenu(nodeActionMenu.node.path, nodeActionMenu.anchor)}
              onRename={renameNodeFromMenu}
              onDelete={deleteNodeFromMenu}
              onOpenInDefaultApp={openNodeInDefaultAppFromMenu}
              onRevealInFinder={revealNodeInFinderFromMenu}
            />
          )}
          </>
        </DesktopOverlayPortal>
      {settingsOverlay}
      {accountCloudSurface}
      {projectNavigationOverlay}
      {projectEntryOverlay}
      <DesktopOverlayPortal appearance={surfaceAppearance}>{cloudLinkDisconnectDialog}</DesktopOverlayPortal>
    </SurfaceAppearanceProvider></WindowNavigationProvider>
  );
}

function isPreviewableAgentImagePath(path: string) {
  return /\.(?:png|jpe?g|gif|webp|avif)$/i.test(path);
}

function hasSameActiveDataNodeIdentity(left: DataNode | null, right: DataNode | null): boolean {
  if (left === right) return true;
  if (!left || !right) return false;
  return left.id === right.id
    && left.path === right.path
    && left.name === right.name
    && left.type === right.type
    && left.mimeType === right.mimeType;
}
