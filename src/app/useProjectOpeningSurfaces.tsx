import type { AccountCloudWorkspace } from "../features/cloud/workbench/useAccountCloudWorkspace";
import type { AppearanceSettingStatus, AppearanceDecisionSource } from "../features/appearance/resolveAppearance";
import type { CloudWorkbench, CloudEntry } from "../features/cloud/files/contracts";
import type { CloudWorkspaceOpeningPhase } from "../features/cloud/files/cloudWorkspaceOpening";
import type { CreateEntryMenuItemKind } from "../features/create-new/createEntryMenuRegistry";
import type { DesktopCreateEntryDraft, DesktopNodeActionMenuDraft, DesktopCreateEntryAnchorInput } from "../features/data-workspace/nodeActions";
import type { DesktopThemeTarget, DesktopThemeColorMode } from "../types/electron";
import type { FileClipboardController } from "../features/data-workspace/useFileClipboard";
import type { FontCategory, FontSourceKind, TypographyRole, ContentFontPreference, TypographyScale } from "../features/typography/fontCatalog";
import type { JSX } from "react";
import type { LightThemePreset, DarkThemePreset } from "../preferences";
import type { MarkdownHeadingScale, MarkdownStrongColor, MarkdownStrongWeight } from "../features/markdown/markdownPresentation";
import type { PreferenceAction } from "../features/settings/preferenceTypes";
import type { CloudSpace, ProjectHomeItem } from "../lib/workspaceHomeModel";
import type { ProjectTarget } from "../features/app-shell/window-project/windowProjectStore";
import { LiveryBanner, resolveLiveryAccent, resolveSpaceLivery } from "../features/cloud/livery";
import { resolveProjectSpace } from "../features/cloud/spaces/spacePresentation";
import type { SubThemeSource } from "../features/themes/themeTypes";
import type { SurfaceAppearanceRootProps } from "../features/appearance/AppearanceRuntime";
import type { ThemeMode, ResolvedTheme } from "../features/appearance/interfaceStyles";
import type { Workspace, DataPort, FileContent, DocumentDataNode, DataNode, ResourceUri, WorkspaceFolderTrustState, EditorPaneLayoutNode, WorkbenchSplitDirection, WorkbenchSplitPlacement, LoadingPlaceholderStyle } from "@puppyone/shared-ui";
import { ProjectOpeningContent, ProjectOpeningSurface } from "./ProjectOpeningSurface";
import { describeProjectOpening } from "../features/app-shell/window-project/projectOpening";

type ProjectOpeningSurfacesInput = {
  accountCloud: AccountCloudWorkspace;
  cloudWorkspaceActive: boolean;
  nativeCloudWorkbench: { service: Readonly<{ workspace: Workspace; folder: Readonly<{ id: string; uri: ResourceUri; name: string; index: number; capabilities: Readonly<{ read: boolean; write: boolean; watch: boolean; execute: boolean; }>; trustState: WorkspaceFolderTrustState; workspace: Readonly<Workspace>; }>; dataPort: DataPort; writable: boolean; invalidateReads: () => void; watch?: ((changed: (paths: readonly string[] | null) => void, failed: (error: Error) => void) => () => void) | undefined; resume?: (() => Promise<unknown>) | undefined; openingProgress?: Readonly<{ getSnapshot: () => CloudWorkspaceOpeningPhase; subscribe: (listener: () => void) => () => void; }> | undefined; handoff?: (() => Readonly<{ identity: string; workspace: CloudWorkbench; root: { entries: CloudEntry[]; }; expiresAt: number; isValid: () => boolean; }> | undefined) | undefined; resolveResource: (path: string | null) => Readonly<{ folder: Readonly<{ id: string; uri: ResourceUri; name: string; index: number; capabilities: Readonly<{ read: boolean; write: boolean; watch: boolean; execute: boolean; }>; trustState: WorkspaceFolderTrustState; workspace: Readonly<Workspace>; }>; providerPath: string | null; resourceUri: ResourceUri; }> | null; getPathForCopy: (path: string) => string; getCachedFileContent?: ((path: string) => FileContent | null) | undefined; }> | null; surfaceService: Readonly<{ workspace: Workspace; folder: Readonly<{ id: string; uri: ResourceUri; name: string; index: number; capabilities: Readonly<{ read: boolean; write: boolean; watch: boolean; execute: boolean; }>; trustState: WorkspaceFolderTrustState; workspace: Readonly<Workspace>; }>; dataPort: DataPort; writable: boolean; invalidateReads: () => void; watch?: ((changed: (paths: readonly string[] | null) => void, failed: (error: Error) => void) => () => void) | undefined; resume?: (() => Promise<unknown>) | undefined; openingProgress?: Readonly<{ getSnapshot: () => CloudWorkspaceOpeningPhase; subscribe: (listener: () => void) => () => void; }> | undefined; handoff?: (() => Readonly<{ identity: string; workspace: CloudWorkbench; root: { entries: CloudEntry[]; }; expiresAt: number; isValid: () => boolean; }> | undefined) | undefined; resolveResource: (path: string | null) => Readonly<{ folder: Readonly<{ id: string; uri: ResourceUri; name: string; index: number; capabilities: Readonly<{ read: boolean; write: boolean; watch: boolean; execute: boolean; }>; trustState: WorkspaceFolderTrustState; workspace: Readonly<Workspace>; }>; providerPath: string | null; resourceUri: ResourceUri; }> | null; getPathForCopy: (path: string) => string; getCachedFileContent?: ((path: string) => FileContent | null) | undefined; }>; surfaceVisited: boolean; dataPort: DataPort | null; visited: boolean; editorWorkbench: { activate: (editorId: string) => void; focusPane: (paneId: string) => void; hydrated: boolean; state: Readonly<{ editors: readonly Readonly<{ id: string; resource: string; resourceUri: ResourceUri; rootUri: ResourceUri | null; label: string; }>[]; activeEditorId: string | null; mostRecentlyUsed: readonly string[]; }>; paneLayout: Readonly<{ root: EditorPaneLayoutNode; activePaneId: string; }>; activePath: string | null; activeEditorId: string | null; activePaneId: string; openDocument: (node: DocumentDataNode) => void; openDocumentAtPaneEdge: (node: DocumentDataNode, targetPaneId: string, direction: WorkbenchSplitDirection, placement: NonNullable<WorkbenchSplitPlacement | undefined>) => void; splitPane: (paneId: string, direction: WorkbenchSplitDirection, placement: NonNullable<WorkbenchSplitPlacement | undefined>) => void; movePane: (sourcePaneId: string, targetPaneId: string, direction: WorkbenchSplitDirection, placement: NonNullable<WorkbenchSplitPlacement | undefined>) => void; moveTab: (editorId: string, targetEditorId: string) => void; closePane: (paneId: string) => void; resizeSplit: (splitId: string, ratio: number) => void; close: (editorId: string) => void; closeUnderResource: (resource: string) => void; rebaseResource: (previousResource: string, nextResource: string) => void; clear: () => void; }; activeNode: DataNode | null; actions: { createEntryDraft: DesktopCreateEntryDraft | null; nodeActionMenu: DesktopNodeActionMenuDraft | null; fileClipboardController: FileClipboardController; resetDataNodeActions: () => void; setCreateEntryDraft: React.Dispatch<React.SetStateAction<DesktopCreateEntryDraft | null>>; setNodeActionMenu: React.Dispatch<React.SetStateAction<DesktopNodeActionMenuDraft | null>>; openCreateEntryMenu: (parentPath: string | null, anchorRect: DesktopCreateEntryAnchorInput) => void; openNodeActionMenu: (node: DataNode, anchorRect: DOMRect, selectedNodes?: readonly DataNode[]) => void; createEntry: (kind: CreateEntryMenuItemKind) => Promise<void>; renameNodeFromMenu: () => Promise<void>; deleteNodeFromMenu: () => Promise<void>; copyNodePathFromMenu: () => Promise<void>; revealNodeInFinderFromMenu: () => Promise<void>; openNodeInDefaultAppFromMenu: () => Promise<void>; }; refreshToken: Readonly<{ sequence: number; entries: readonly Readonly<{ sequence: number; rootUri: ResourceUri | null; paths: readonly string[] | null; }>[]; }>; contentSettledKey: string; refresh: (resources?: readonly string[] | null) => void; onActivePathChange: (path: string | null, node?: DataNode | null | undefined) => Promise<void>; setActiveNode: React.Dispatch<React.SetStateAction<DataNode | null>>; closeEditor: (editorId: string) => Promise<void>; resumeWorkspace: () => Promise<void>; error: string | null; };
  projectCatalog: { items: ProjectHomeItem[]; status: "error" | "loading" | "ready" | "signed-out"; settled: boolean; refresh: () => void; };
  spaces?: readonly CloudSpace[];
  projectNavigation: { select: (target: ProjectTarget) => Promise<void>; cancel: () => void; pending: ProjectTarget | null; };
  /** A project this window is bringing back is opening too, and looks the same. */
  restoringProject: ProjectTarget | null;
  projectRailLayout: { leadingRailWidth: number; leadingRailMinWidth: number; leadingRailMaxWidth: number; leadingRailCollapsed: boolean; leadingRailCollapsedWidth: number; leadingRailCollapseThreshold: number; resizableLeadingRail: boolean; onLeadingRailCollapsedChange: (collapsed: boolean) => void; onLeadingRailWidthChange: PreferenceAction<number>; };
  railOwnsProject: boolean;
  renderProjectRail: (activeWorkspace: Workspace, expanded: boolean, activeCloudProjectId?: string | null | undefined) => JSX.Element;
  surfaceAppearance: { readonly revision: string; readonly appearance: Readonly<{ rootThemeId: "default" | "windows-xp"; interfaceStyle: "default" | "windows-xp"; profile: { readonly family: "default"; readonly variant: "product"; readonly palette: "adaptive"; } | { readonly family: "windows-xp"; readonly variant: "luna"; readonly palette: "blue"; }; tokenSet: string; composition: { readonly shell: "default-shell-v1"; readonly titlebar: "default-titlebar-v1"; readonly navigation: "sidebar-bottom-footer"; readonly locationBar: "none"; readonly scrollbar: "product-modern-v1"; readonly iconPack: "product-v1"; } | { readonly shell: "windows-xp-shell-v1"; readonly titlebar: "windows-xp-luna-titlebar-v1"; readonly navigation: "sidebar-bottom-footer"; readonly locationBar: "workspace-path-v1"; readonly scrollbar: "windows-xp-classic-v1"; readonly iconPack: "windows-xp-native-v1"; }; subTheme: Readonly<{ id: string; family: string; name: string; version: string; contractVersion: number; author?: string | undefined; compatibleRootThemeIds: readonly string[]; targets: readonly DesktopThemeTarget[]; source: SubThemeSource; variants: Readonly<Partial<Record<DesktopThemeColorMode, Readonly<{ compiledCss: Readonly<Partial<Record<DesktopThemeTarget, string>>>; }>>>>; firstPaint?: Readonly<Partial<Record<DesktopThemeColorMode, Readonly<{ background: string; colorScheme: DesktopThemeColorMode; }>>>> | undefined; legacyPresets?: Readonly<{ light?: LightThemePreset | undefined; dark?: DarkThemePreset | undefined; }> | undefined; }>; subThemeId: string; requestedColorMode: ThemeMode; effectiveColorMode: ResolvedTheme; legacyThemePreset: string; appearanceRevision: string; diagnostics: readonly Readonly<{ code: "sub-theme-missing" | "sub-theme-incompatible" | "sub-theme-mode-unsupported"; requestedSubThemeId: string; effectiveSubThemeId: string; }>[]; decisions: Readonly<{ subTheme: Readonly<{ requestedValue: string; effectiveValue: string; status: AppearanceSettingStatus; source: AppearanceDecisionSource; reasonKey?: string | undefined; allowedValues?: readonly string[] | undefined; }>; themeMode: Readonly<{ requestedValue: ThemeMode; effectiveValue: ThemeMode; status: AppearanceSettingStatus; source: AppearanceDecisionSource; reasonKey?: string | undefined; allowedValues?: readonly ThemeMode[] | undefined; }>; sidebarNavigationLayout: Readonly<{ requestedValue: "bottom-horizontal"; effectiveValue: "bottom-horizontal"; status: AppearanceSettingStatus; source: AppearanceDecisionSource; reasonKey?: string | undefined; allowedValues?: readonly "bottom-horizontal"[] | undefined; }>; fileIconTheme: Readonly<{ requestedValue: "default"; effectiveValue: "default"; status: AppearanceSettingStatus; source: AppearanceDecisionSource; reasonKey?: string | undefined; allowedValues?: readonly "default"[] | undefined; }>; }>; themeMode: ThemeMode; sidebarNavigationLayout: "bottom-horizontal"; sidebarNavigationPlacement: "bottom"; sidebarNavigationOrientation: "horizontal"; fileIconTheme: "default"; }>; readonly typography: Readonly<{ ui: Readonly<{ id: string; label: string; description: string; family: string; category: FontCategory; source: FontSourceKind; roles: readonly TypographyRole[]; }>; content: Readonly<{ id: string; label: string; description: string; family: string; category: FontCategory; source: FontSourceKind; roles: readonly TypographyRole[]; }>; editorContentOverride: Readonly<{ id: string; label: string; description: string; family: string; category: FontCategory; source: FontSourceKind; roles: readonly TypographyRole[]; }> | null; editorContentDecision: Readonly<{ requestedValue: ContentFontPreference; effectiveFontId: string | null; source: "theme" | "user" | "fallback"; }>; code: Readonly<{ id: string; label: string; description: string; family: string; category: FontCategory; source: FontSourceKind; roles: readonly TypographyRole[]; }>; terminal: Readonly<{ id: string; label: string; description: string; family: string; category: FontCategory; source: FontSourceKind; roles: readonly TypographyRole[]; }>; scale: TypographyScale; }>; readonly markdownPresentation: Readonly<{ headingScale: MarkdownHeadingScale; strongColor: MarkdownStrongColor; strongWeight: MarkdownStrongWeight; }>; readonly markdownContentFont: Readonly<{ requestedValue: ContentFontPreference; effectiveFontId: string | null; source: "theme" | "user" | "fallback"; }>; readonly loadingPlaceholderStyle: LoadingPlaceholderStyle; readonly rootProps: SurfaceAppearanceRootProps; };
  workspace: Readonly<Workspace> | null;
};

/**
 * What the window shows while another project is on its way in: inside the shell
 * of the project on screen, or in a window of its own when there is none yet.
 */
export function useProjectOpeningSurfaces({
  accountCloud, cloudWorkspaceActive, nativeCloudWorkbench, projectCatalog, spaces = [], projectNavigation, restoringProject,
  projectRailLayout, railOwnsProject, renderProjectRail, surfaceAppearance, workspace,
}: ProjectOpeningSurfacesInput) {
  const opening = projectNavigation.pending ?? restoringProject;
  const cancelCloudOpening = () => { projectNavigation.cancel(); accountCloud.cancel(); };
  const projectOpening = describeProjectOpening({
    opening,
    displayedPath: cloudWorkspaceActive ? null : workspace?.path ?? null,
    displayedCloudProjectId: cloudWorkspaceActive && accountCloud.context.status === "resolved" ? accountCloud.context.projectId : null,
    projectItems: projectCatalog.items,
    preparedCloudProjectName: accountCloud.preparation?.projectName,
  });
  const openingCloudProjectId = opening?.kind === "cloud" ? opening.projectId : undefined;
  const openingSpace = projectOpening?.location === "cloud"
    ? resolveProjectSpace({ spaces, projectId: openingCloudProjectId, items: projectCatalog.items })
    : null;
  const openingLiverySpec = projectOpening?.location === "cloud"
    ? resolveSpaceLivery(openingSpace ?? { id: openingCloudProjectId ?? "cloud" })
    : null;
  const openingLivery = openingLiverySpec
    ? <LiveryBanner family={openingLiverySpec.family} seed={openingLiverySpec.seed} />
    : undefined;
  const openingLiveryAccent = openingLiverySpec
    ? resolveLiveryAccent(openingLiverySpec.family, openingLiverySpec.seed)
    : undefined;
  const projectOpeningWait = projectOpening && { location: projectOpening.location,
    progress: accountCloud.preparation?.progress, onCancel: projectOpening.location === "cloud" ? cancelCloudOpening : undefined };
  const projectOpeningInWindow = projectOpeningWait
    ? {
        location: projectOpeningWait.location,
        content: <ProjectOpeningContent {...projectOpeningWait} />,
        livery: openingLivery,
        liveryAccent: openingLiveryAccent,
      }
    : null;
  const openingProjectRail = railOwnsProject ? { ...projectRailLayout,
    renderLeadingRail: ({ expanded }: { expanded: boolean }) => renderProjectRail(
      nativeCloudWorkbench.surfaceService.workspace, expanded, openingCloudProjectId) } : undefined;
  // With a project on screen the wait happens in its shell; from the Homepage there is none yet.
  const projectOpeningSurface = projectOpening && projectOpeningWait && !workspace && !cloudWorkspaceActive
    ? <ProjectOpeningSurface {...projectOpeningWait} appearance={surfaceAppearance}
      livery={openingLivery} liveryAccent={openingLiveryAccent}
      projectName={projectOpening.projectName} projectRail={openingProjectRail} />
    : null;
  return {
    projectOpening, projectOpeningInWindow, projectOpeningSurface,
  };
}
