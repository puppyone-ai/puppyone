import { useDesktopPreference, useDesktopAppearance } from "../features/settings";
import { cloudProjectAddress, resolveProjectPlaceMenu } from "../features/app-shell/project-place/projectPlaceMenuState";
import { useMemo, useRef, useState, type ComponentProps, type ReactNode } from "react";
import { createWorkspaceResourceUri } from "@puppyone/shared-ui";
import type { ProjectShell } from "../components/ProjectShell";
import { ProjectWindow, type ProjectWindowOpening } from "./ProjectWindow";
import type { ResolvedSurfaceAppearance } from "../features/appearance/AppearanceRuntime";
import { DesktopTitlebarContext } from "../features/app-shell/DesktopTitlebarContext";
import { DesktopShellLocationBar } from "../features/app-shell/DesktopShellLocationBar";
import { AuxiliaryWorkbenchPanel } from "../features/app-shell/auxiliary-workbench/AuxiliaryWorkbenchPanel";
import { EditorHeaderTabs } from "../features/editor-workbench/header/EditorHeaderTabs";
import { DesktopCloudFileWorkspace, type CloudFileSurfaceProps } from "../features/cloud/workbench/DesktopCloudFileWorkspace";
import type { NativeCloudWorkbench } from "../features/cloud/workbench/useNativeCloudWorkbench";
import type { RemoteFolderWorkbench } from "../features/remote-workbench/useRemoteFolderWorkbench";
import type { DesktopCloudSession } from "../lib/cloudApi";
import { CloudWorkspaceHeaderTools } from "../features/cloud/workbench/CloudWorkspaceHeaderTools";
import { CloudWorkspaceAgentMark, CloudWorkspaceAgentPeople } from "./CloudWorkspaceAgentPeople";
import { CloudWorkspaceMemberPeople } from "./CloudWorkspaceMemberPeople";
import { LiveryBanner, resolveLiveryAccent, resolveSpaceLivery } from "../features/cloud/livery";
import { useCloudWorkspacePresence } from "../features/cloud/workbench/useCloudWorkspacePresence";
import { useSpaceName } from "../features/cloud";
import type { ProjectCloudContext } from "../features/cloud/project/context";
import type { ProjectTarget } from "../features/app-shell/window-project/windowProjectStore";
import type { CloudSpace, ProjectHomeItem } from "../lib/workspaceHomeModel";
import { useCloudAgentWorkspace } from "../features/cloud/agent/useCloudAgentWorkspace";
import { CloudWorkspaceSidebar } from "../features/cloud/workbench/CloudWorkspaceSidebar";
import { useCloudWorkspaceSidebar, type CloudWorkspaceSidebarController } from "../features/cloud/workbench/useCloudWorkspaceSidebar";

const noop = () => undefined;

export type AccountCloudWorkspacePresentation = Readonly<{
  content: ReactNode;
  locationBar: ReactNode;
  titlebarTabs: ReactNode;
}>;

/** Build a remote folder's body (Cloud or another computer) while leaving window chrome to its caller. */
export function useAccountCloudWorkspacePresentation({ workbench, onOpenSettings, settingsOpen = false, showWorkspaceNavigation = true, sidebarUtility }: {
  workbench: RemoteFolderWorkbench;
  onOpenSettings: () => void;
  settingsOpen?: boolean;
  showWorkspaceNavigation?: boolean;
  sidebarUtility?: ReactNode;
}): AccountCloudWorkspacePresentation {
  const { resolvedAppearance } = useDesktopAppearance();
  const { service, editorWorkbench, actions } = workbench;
  if (!service || !workbench.visited) return { content: null, locationBar: null, titlebarTabs: null };
  const surfaceProps: CloudFileSurfaceProps = {
    showSaveStatus: true, viewerExtensionAdapter: null, sidebarUtility,
    navigation: { activeView: "data", availableSurfaceIds: ["data"], gitEnabled: false,
      gitIncomingCount: 0, gitOperationLoading: null, gitStatus: null, workspaceChangeCount: 0,
      onNavigate: noop, onOpenPlugins: noop, onOpenSettings,
      pluginsOpen: false, settingsOpen, showPlugins: false, showSettings: true, showWorkspaceNavigation },
  };
  const titlebarTabs = <EditorHeaderTabs activeEditorId={editorWorkbench.activeEditorId} editors={editorWorkbench.state.editors}
    storageIdentity={workbench.dataPort?.documentPersistence?.storageIdentity ?? null}
    onActivate={editorWorkbench.activate} onClose={workbench.closeEditor} onMove={editorWorkbench.moveTab}
    onCreate={service.writable ? (anchor) => actions.openCreateEntryMenu(service.folder.uri, anchor) : undefined} />;
  const locationBar = resolvedAppearance.composition.locationBar === "workspace-path-v1" ? <DesktopShellLocationBar
    path={service.resolveResource(editorWorkbench.activePath ?? workbench.activeNode?.path ?? null)?.providerPath ?? ""}
    onNavigate={async (path) => { if (path.trim()) await workbench.onActivePathChange(createWorkspaceResourceUri(service.folder.uri, path.trim())); }} /> : null;
  return {
    content: <DesktopCloudFileWorkspace workbench={workbench} surfaceProps={surfaceProps} providerStateContent={null} />,
    locationBar,
    titlebarTabs,
  };
}

/** Cloud project surface used when no local folder is open. With a local folder
 * open, the retained local shell embeds the presentation above instead. */
export function AccountCloudWorkspaceSurface({ opening, workbench, presentation, active, organizationName, space = null, spaces, appearance, onHome, context, session, apiBaseUrl, onSessionChange, projectItems, pendingProject, onSelectProject, onSelectCloudProject, onCreateProject, projectRail, agent: suppliedAgent, sidebar: suppliedSidebar }: {
  /** Another project on its way into this window: its name and its wait. */
  opening?: ProjectWindowOpening & Readonly<{ projectName: string }>;
  workbench: NativeCloudWorkbench;
  presentation: AccountCloudWorkspacePresentation;
  active: boolean;
  /** The organization that holds this Cloud project, once known; the Header states it as the project's place. */
  organizationName?: string | null;
  /** The Space that holds this Cloud project, once the account's catalog names it. */
  space?: CloudSpace | null;
  /** Every Space this account reaches, so the project menu lists projects by their place. */
  spaces?: readonly CloudSpace[];
  agent?: ReturnType<typeof useCloudAgentWorkspace>;
  sidebar?: CloudWorkspaceSidebarController;
  appearance: ResolvedSurfaceAppearance;
  onHome: () => void;
  projectItems: readonly ProjectHomeItem[];
  pendingProject?: ProjectTarget | null;
  projectRail?: Pick<ComponentProps<typeof ProjectShell>, "renderLeadingRail"
    | "leadingRailWidth" | "leadingRailMinWidth" | "leadingRailMaxWidth"
    | "leadingRailCollapsed" | "leadingRailCollapsedWidth" | "leadingRailCollapseThreshold"
    | "resizableLeadingRail" | "onLeadingRailCollapsedChange" | "onLeadingRailWidthChange">;
  onSelectProject: (path: string) => void;
  onSelectCloudProject: (projectId: string) => void;
  onCreateProject: () => void;
  session: DesktopCloudSession | null;
  context: ProjectCloudContext;
  apiBaseUrl: string;
  onSessionChange: (session: DesktopCloudSession | null) => void;
}) {
  const rightSidebarWidth = useDesktopPreference(s => s.rightSidebarWidth);
  const setRightSidebarWidth = useDesktopPreference(s => s.setRightSidebarWidth);
  const editorTabsInHeader = useDesktopPreference(s => s.experimentalSettings.enableEditorTabsInHeader);
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const spaceName = useSpaceName();
  const ownAgent = useCloudAgentWorkspace({ context: suppliedAgent ? null : context, session, apiBaseUrl,
    active: !suppliedAgent && active, onPublication: workbench.refresh });
  const agent = suppliedAgent ?? ownAgent;
  const ownSidebar = useCloudWorkspaceSidebar({ context, session, apiBaseUrl, active: !suppliedSidebar && active, agent });
  const sidebar = suppliedSidebar ?? ownSidebar;
  const { service } = workbench;
  const activeFilePath = service
    ? service.resolveResource(workbench.editorWorkbench.activePath ?? workbench.activeNode?.path ?? null)?.providerPath ?? null
    : null;
  const presence = useCloudWorkspacePresence({
    projectId: service?.workspace.projectId,
    orgId: space?.id ?? null,
    activePath: activeFilePath,
    session,
    apiBaseUrl,
    onSessionChange,
    active: Boolean(active && service && workbench.visited),
  });
  const starMembers = useMemo(
    () => presence.members.map((member) => ({ id: member.userId, here: member.here, working: member.working })),
    [presence.members],
  );
  if (!service || !workbench.visited) return null;
  const livery = resolveSpaceLivery(space ?? { id: service.workspace.projectId ?? "cloud" });
  const liveryAccent = resolveLiveryAccent(livery.family, livery.seed);
  const displaySpaceName = space ? spaceName(space) : organizationName ?? null;
  const placeMenu = { menu: resolveProjectPlaceMenu({ place: "cloud", address: cloudProjectAddress(organizationName), space }) };
  // The rail states the Project it is switching between, so the hosted Header
  // keeps only the place, with the way to Home and the account.
  const projectContext = !active ? null : <DesktopTitlebarContext open={menuOpen} refObject={menuRef}
        projectHidden={Boolean(projectRail)}
        titlebarLabel={opening?.projectName ?? service.workspace.name} workspace={service.workspace} workspaceFolders={[service.folder]}
        multiRootWorkspacesEnabled={false} placeMenu={opening ? null : placeMenu}
        onClose={() => setMenuOpen(false)} onToggle={() => setMenuOpen((current) => !current)}
        projectItems={projectItems} spaces={spaces} pendingProject={pendingProject} onSelectProject={onSelectProject} onSelectCloudProject={onSelectCloudProject}
        onCreateProject={onCreateProject} onHome={onHome} />;
  return <ProjectWindow location="cloud" hosted active={active} opening={opening} appearance={appearance}
    rootAttributes={{ hidden: !active, style: active ? undefined : { display: "none" },
      "data-active-cloud-project": service.workspace.projectId ?? undefined }}
      {...projectRail}
      titlebarLivery={active ? (
        <LiveryBanner
          family={livery.family}
          seed={livery.seed}
          members={starMembers}
          activityBuckets={presence.activityBuckets}
        />
      ) : undefined}
      titlebarLiveryActive={active}
      titlebarLiveryAccent={liveryAccent}
      titlebarActions={active && <>
        <CloudWorkspaceMemberPeople members={presence.members} spaceName={displaySpaceName} />
        <CloudWorkspaceHeaderTools context={context} session={session}
          apiBaseUrl={apiBaseUrl} onSessionChange={onSessionChange} agentOpen={agent.open} onToggleAgent={sidebar.toggleAgent}
          onOpenHistory={sidebar.historyAvailable ? sidebar.openHistory : undefined}
          renderPeople={people => <CloudWorkspaceAgentPeople {...people} />}
          renderAgentMark={agent => <CloudWorkspaceAgentMark {...agent} />} />
      </>}
      titlebarSidebarSlot={projectContext}
      titlebarTabs={editorTabsInHeader ? presentation.titlebarTabs : undefined}
      alignTitlebarTabsToExplorer={editorTabsInHeader}
      locationBar={presentation.locationBar}
      rightSidebarOpen={sidebar.open} rightSidebarWidth={rightSidebarWidth} resizableRightSidebar
      onRightSidebarOpenChange={sidebar.setOpen} onRightSidebarWidthChange={setRightSidebarWidth}
      rightSidebar={pane => <CloudWorkspaceSidebar sidebar={sidebar} agent={agent} context={context}
        session={session} apiBaseUrl={apiBaseUrl} active={active && pane.contentVisible} title={service.workspace.name}
        revisionKey={workbench.contentSettledKey} onSessionChange={onSessionChange}
        workbenchPanel={AuxiliaryWorkbenchPanel} />}>
      {presentation.content}
  </ProjectWindow>;
}
