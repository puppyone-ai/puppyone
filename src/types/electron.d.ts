import type {
  AiEditRequest,
  AppPreviewResult,
  DataNode,
  FileContent,
  Workspace,
} from "@puppyone/shared-ui";
import type { AppLanguagePreference, LocaleState } from "@puppyone/localization/core";
import type { LocalAgentSetupRequest, LocalAgentSetupSnapshot, LocalAgentSetupAction, LocalAgentSetupActionResult } from "../../shared/local-agent-installation/setup-types";
import type { LocalComputersBridge } from "../../shared/local-computers/types";
import type { HostCatalogDevice, HostFileOperation, HostFolderEvent, HostFolderResult, HostLauncher, HostSession,
  HostSharingStatus, HostTerminalEvent, RecentHostFolder } from "../../shared/host-contract/types";
import type { ModelConnectionSnapshot, ModelConnectionCandidate, ModelConnectionResult, SaveModelConnectionRequest } from "../../shared/model-connections/types";
import type { ImportResource, ImportResourcePage, ImportProgress } from "../../shared/project-import/contract.mjs";
import type { DesktopTerminalLauncherId } from "../features/desktop-terminal/model/terminalLaunchers";
import type {
  AgentAccountReadRequest,
  AgentAccountState,
  AgentApprovalResolution,
  AgentEvent,
  AgentLocalConnectionsRequest,
  AgentLocalConnectionsSnapshot,
  AgentModel,
  AgentModelsListRequest,
  AgentProviderInspection,
  AgentQuestionResolution,
  AgentReplayRequest,
  AgentRuntimeRequest,
  AgentSessionCloseRequest,
  AgentSessionCreateRequest,
  AgentSessionMutationRequest,
  AgentSessionOpenRequest,
  AgentSessionOpenResult,
  AgentSessionResumeRequest,
  AgentSessionSnapshot,
  AgentSessionAttachRequest,
  AgentSessionFeedAckRequest,
  AgentSessionFeedReceipt,
  AgentSessionDetachRequest,
  AgentSessionFrame,
  AgentSessionsListRequest,
  AgentSessionsListResponse,
  AgentTurnInterruptRequest,
  AgentTurnStartRequest,
  AgentTurnSteerRequest,
} from "../../shared/agent-contract/types";
import type {
  AgentActivityEnrollmentSnapshot,
  AgentActivityEvent,
  AgentActivitySnapshot,
} from "../../shared/agent-activity-contract/types";
import type {
  CloudInitializationCleanupRequest,
  CloudInitializationErrorCode,
  CloudInitializationIdentityRequest,
  CloudInitializationProgress,
  CloudInitializationProgressStage,
  CloudInitializationResult,
  CloudInitializationStartRequest,
  CloudInitializationState,
  CloudInitializationTransfer,
} from "./cloudInitialization";

export type {
  CloudInitializationAction,
  CloudInitializationCleanupRequest,
  CloudInitializationCleanupState,
  CloudInitializationErrorCode,
  CloudInitializationIdentityRequest,
  CloudInitializationLocalState,
  CloudInitializationProgress,
  CloudInitializationProgressStage,
  CloudInitializationProjectState,
  CloudInitializationPushState,
  CloudInitializationResult,
  CloudInitializationStartRequest,
  CloudInitializationState,
} from "./cloudInitialization";

export type GitStatusEntry = {
  path: string;
  oldPath: string | null;
  staged: string | null;
  unstaged: string | null;
  status: string;
  conflict?: boolean;
};

export type GitSourceControlResourceStatus =
  | "added"
  | "modified"
  | "deleted"
  | "renamed"
  | "copied"
  | "untracked"
  | "conflict"
  | "changed";

export type GitSourceControlResourceGroupId = "merge" | "index" | "workingTree" | "untracked";

export type GitSourceControlResource = {
  id: string;
  group: GitSourceControlResourceGroupId;
  path: string;
  oldPath: string | null;
  status: GitSourceControlResourceStatus;
  staged: boolean;
  conflict: boolean;
  letter: string;
};

export type GitSourceControlResourceGroup = {
  id: GitSourceControlResourceGroupId;
  label: string;
  resources: GitSourceControlResource[];
};

export type GitCommitChangeStatus = "added" | "modified" | "deleted" | "renamed" | "copied" | "changed";

export type GitCommitChange = {
  path: string;
  oldPath: string | null;
  status: GitCommitChangeStatus;
  additions: number | null;
  deletions: number | null;
};

export type GitCommitSummary = {
  commit_id: string;
  parent_ids: string[];
  author_name: string;
  author_email: string;
  created_at: string | null;
  message: string;
  graph_prefix?: string;
  graph_continuation_prefixes?: string[];
  changes: GitCommitChange[];
};

export type GitDiffLine = {
  kind: "hunk" | "add" | "remove" | "context";
  text: string;
  oldLine?: number;
  newLine?: number;
};

export type GitRevisionMissingSide = {
  kind: "missing";
  identity: string;
  size: 0;
  mimeType: null;
  reason: string;
};

export type GitRevisionTextSide = {
  kind: "text";
  identity: string;
  size: number;
  mimeType: string | null;
  content: string;
};

export type GitRevisionResourceSide = {
  kind: "resource";
  identity: string;
  size: number;
  mimeType: string | null;
  handle: string;
};

export type GitRevisionUnavailableSide = {
  kind: "unavailable";
  identity: string;
  size: number | null;
  mimeType: string | null;
  reason: string;
  message: string;
};

export type GitRevisionSide =
  | GitRevisionMissingSide
  | GitRevisionTextSide
  | GitRevisionResourceSide
  | GitRevisionUnavailableSide;

export type GitRevisionPair = {
  repositoryIdentity: string;
  selectionIdentity: string;
  sessionId: string;
  scope: GitWorkingDiffScope;
  path: string;
  oldPath: string | null;
  status: GitCommitChangeStatus | "untracked";
  before: GitRevisionSide;
  after: GitRevisionSide;
};

export type GitFileDiff = GitCommitChange & {
  binary: boolean;
  mimeType?: string | null;
  revisionPair?: GitRevisionPair;
  lines: GitDiffLine[];
  truncated?: boolean;
  omittedLines?: number;
};

export type GitCommitDetail = {
  commit_id: string;
  files: GitFileDiff[];
};

export type GitBranchSummary = {
  name: string;
  current: boolean;
  remote: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  lastCommitId: string | null;
  lastCommitMessage: string | null;
  lastCommitDate: string | null;
  lastCommitAuthorName?: string | null;
};

export type GitRemoteSummary = {
  name: string;
  fetchUrl: string | null;
  pushUrl: string | null;
  branches: string[];
};

export type GitFileChangeSummary = {
  total: number;
  added: number;
  modified: number;
  deleted: number;
  renamed: number;
  copied: number;
  changed: number;
};

export type GitSyncTargetSummary = {
  remote: string | null;
  branch: string | null;
  ref: string | null;
  exists: boolean;
  ahead: number;
  behind: number;
  incomingFileSummary?: GitFileChangeSummary;
  incomingPreview: GitSourceControlResource[];
  outgoingPreview: GitSourceControlResource[];
};

export type GitSourceControlRemoteSummary = {
  target: GitSyncTargetSummary | null;
  currentBranch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  incomingFileSummary?: GitFileChangeSummary;
  incomingPreview: GitSourceControlResource[];
  outgoingPreview: GitSourceControlResource[];
  canPull: boolean;
  canPush: boolean;
  canSync: boolean;
  canPublish: boolean;
  state:
    | "no-repository"
    | "no-remote"
    | "no-branch"
    | "publish"
    | "incoming"
    | "outgoing"
    | "diverged"
    | "synced";
};

export type GitRepositoryOperationKind = "merge" | "rebase" | "cherry-pick" | "revert";

export type GitRepositoryOperationState = {
  kind: GitRepositoryOperationKind;
  canContinue: boolean;
  canAbort: boolean;
};

export type GitSourceControlSnapshot = {
  input: {
    placeholder: string;
    defaultMessage: string;
  };
  groups: GitSourceControlResourceGroup[];
  operation?: GitRepositoryOperationState | null;
  remote: GitSourceControlRemoteSummary;
  actions: {
    canStageAll: boolean;
    canUnstageAll: boolean;
    canDiscardAll: boolean;
    canCommit: boolean;
    canContinue?: boolean;
    canAbort?: boolean;
  };
};

export type GitWorkingDiffScope = "staged" | "unstaged" | "untracked" | "remote" | "committed";

export type GitEffectiveHostingKind = "github" | "puppyone-cloud" | "generic-git" | "local-only";

export type GitEffectiveHostingReason =
  | "configured"
  | "remote-detected"
  | "upstream-detected"
  | "missing-remote"
  | "local-only"
  | "no-repository";

export type GitEffectiveHostingIdentity = {
  provider: Extract<GitEffectiveHostingKind, "github" | "puppyone-cloud">;
  label: string;
  href: string | null;
};

export type GitEffectiveHosting = {
  kind: GitEffectiveHostingKind;
  remoteName: string | null;
  branchName: string | null;
  ref: string | null;
  ready: boolean;
  reason: GitEffectiveHostingReason;
  identity: GitEffectiveHostingIdentity | null;
};

/**
 * What a folder would make reachable. Ignore rules are already applied, so the
 * numbers describe the files that actually leave this Mac. `truncated` means
 * the folder is larger than a summary can honestly count, and the count is a
 * floor rather than a total.
 */
export type WorkspacePublishScope = {
  files: number;
  bytes: number;
  truncated: boolean;
};

export type GitStatusSnapshot = {
  isRepo: boolean;
  branch: string | null;
  headCommitId: string | null;
  totalCommits: number;
  entries: GitStatusEntry[];
  stagedEntries: GitStatusEntry[];
  unstagedEntries: GitStatusEntry[];
  untrackedEntries: GitStatusEntry[];
  branches: GitBranchSummary[];
  remotes: GitRemoteSummary[];
  syncTarget: GitSyncTargetSummary | null;
  effectiveHosting: GitEffectiveHosting;
  sourceControl: GitSourceControlSnapshot;
  commits: GitCommitSummary[];
  allCommits: GitCommitSummary[];
  statusLimit: number;
  didHitStatusLimit: boolean;
};

// Transitional type aliases for the rest of the Cloud surface. They point to
// the independent v2 contract and do not retain v1 phase/boolean semantics.
export type CloudPublishErrorCode = CloudInitializationErrorCode;
export type CloudPublishProgressStage = CloudInitializationProgressStage;
export type CloudPublishState = CloudInitializationState;
export type CloudPublishProgress = CloudInitializationProgress;
export type CloudPublishTransfer = CloudInitializationTransfer;
export type CloudPublishResult = CloudInitializationResult;
export type CloudPublishIdentityRequest = CloudInitializationIdentityRequest;
export type CloudPublishStartRequest = CloudInitializationStartRequest;
export type CloudPublishAbandonRequest = CloudInitializationCleanupRequest;

export type CloudGitConnectRequest = CloudPublishIdentityRequest & {
  projectId: string;
};

export type CloudGitConnectAbandonRequest = CloudGitConnectRequest & {
  operationId: string;
};

export type CloudGitConnectResult =
  | {
    ok: true;
    gitStatus: GitStatusSnapshot;
    projectId: string;
    target: { kind: "project_root"; project_id: string };
  }
  | {
    ok: false;
    operationId: string | null;
    state: null;
    error: { code: CloudPublishErrorCode; retryable: boolean; message?: string };
  };

export type GitBranchGraphSnapshot = {
  isRepo: boolean;
  branch: string | null;
  headCommitId: string | null;
  branches: GitBranchSummary[];
  commits: GitCommitSummary[];
  allCommits: GitCommitSummary[];
};

export type TerminalCreateRequest = {
  creationId?: string;
  projectContext?: import("../../shared/project-session-contract/types").ProjectSessionContext;
  id: string;
  /** Explicit Folder capability required when a window has multiple roots. */
  rootPath: string;
  cwd: string;
  cols: number;
  rows: number;
  launcherId?: DesktopTerminalLauncherId;
  defaultColors?: {
    foreground: [number, number, number];
    background: [number, number, number];
  };
};

export type TerminalAppearanceRequest = {
  projectContext?: import("../../shared/project-session-contract/types").ProjectSessionContext;
  instanceId?: string;
  id: string;
  defaultColors: {
    foreground: [number, number, number];
    background: [number, number, number];
  };
};

export type TerminalAgentId = import("../../shared/local-agent-installation/types").LocalAgentInstallationId;
export type LocalAgentInstallationSnapshot = import("../../shared/local-agent-installation/types").LocalAgentInstallationSnapshot;
export type LocalAgentInstallationProgressEvent = import("../../shared/local-agent-installation/types").LocalAgentInstallationProgressEvent;

export type TerminalCreateResult = {
  instanceId?: string;
  id: string;
  pid: number | null;
  shell: string;
  inputShell: string;
  cwd: string;
};

export type TerminalInputRequest = {
  projectContext?: import("../../shared/project-session-contract/types").ProjectSessionContext;
  instanceId?: string;
  id: string;
  data: string;
};

export type TerminalResizeRequest = {
  projectContext?: import("../../shared/project-session-contract/types").ProjectSessionContext;
  instanceId?: string;
  id: string;
  cols: number;
  rows: number;
};

export type TerminalDataEvent = {
  id: string;
  instanceId?: string;
  data: string;
};

export type TerminalExitEvent = {
  id: string;
  instanceId?: string;
  code: number | null;
  signal: string | null;
};

export type DesktopUpdateStatus =
  | "disabled"
  | "idle"
  | "checking"
  | "not-available"
  | "available"
  | "downloading"
  | "downloaded"
  | "installing"
  | "blocked"
  | "error";

export type DesktopBuildChannel = "dev" | "internal" | "stable";

export type DesktopPlatform = "macos" | "windows" | "linux";
export type DesktopArchitecture = "x64" | "arm64";

export type DesktopPlatformCapabilities = {
  readonly schemaVersion: 1;
  readonly platform: DesktopPlatform;
  readonly arch: DesktopArchitecture;
  readonly primaryModifier: "meta" | "control";
  readonly windowChrome: {
    readonly mode: "native" | "overlay" | "custom";
  };
  readonly credentialStorage: {
    readonly available: boolean;
    readonly locked: boolean;
    readonly strength: "os-backed" | "unavailable";
    readonly backend: string | null;
  };
  readonly documentConversion: {
    readonly supportedInputs: ReadonlyArray<string>;
  };
  readonly updater: {
    readonly supported: boolean;
    readonly installMode: "squirrel" | "nsis" | "appimage" | "manual";
  };
};

export type DesktopTelemetryLevel = "off" | "basic";

export type DesktopTelemetryState = {
  readonly schemaVersion: 2;
  readonly defaultLevel: DesktopTelemetryLevel;
  readonly level: DesktopTelemetryLevel;
  readonly effectiveLevel: DesktopTelemetryLevel;
  readonly enabled: boolean;
  readonly eligible: boolean;
  readonly disabledReason: string | null;
  readonly noticeVersion: number;
  readonly noticeSeenVersion: number;
  readonly noticeRequired: boolean;
  readonly transportConfigured: boolean;
  readonly queuedEventCount: number;
};

export type DesktopTelemetryDisclosure = {
  readonly schemaVersion: 2;
  readonly noticeVersion: number;
  readonly levels: ReadonlyArray<{
    readonly id: DesktopTelemetryLevel;
    readonly sendsData: boolean;
    readonly description: string;
  }>;
  readonly events: ReadonlyArray<{
    readonly name: string;
    readonly purpose: string;
    readonly maximumFrequency: string;
    readonly identifierRotation: string;
    readonly fields: ReadonlyArray<string>;
  }>;
  readonly neverCollected: ReadonlyArray<string>;
};

export type DesktopBuildInfo = {
  readonly schemaVersion: 1;
  readonly product: "puppyone-desktop";
  readonly channel: DesktopBuildChannel;
  readonly baseVersion: string;
  readonly version: string;
  readonly buildId: string;
  readonly platformBuildNumber: string | null;
  readonly commitSha: string;
  readonly builtAt: string;
  readonly sourceDirty: boolean;
};

export type DesktopUpdateInfo = {
  version: string | null;
  releaseName: string | null;
  releaseDate: string | null;
  releaseNotes: string | null;
} | null;

export type DesktopUpdateProgress = {
  percent: number;
  bytesPerSecond: number;
  transferred: number;
  total: number;
} | null;

export type DesktopUpdateBlocker = {
  id: string;
  label: string;
  detail: string | null;
};

export type DesktopUpdateState = {
  status: DesktopUpdateStatus;
  currentVersion: string;
  channel: DesktopBuildChannel;
  automaticallyDownloadUpdates: boolean;
  availableVersion: string | null;
  updateInfo: DesktopUpdateInfo;
  progress: DesktopUpdateProgress;
  blockers: DesktopUpdateBlocker[];
  error: string | null;
  reason: string | null;
  lastCheckedAt: string | null;
  updatedAt: string;
};

export type GitAutoCommitWorkspacePolicy = {
  enabled: boolean;
  scope: "untracked-only";
  minimumIntervalMs: number;
  quietPeriodMs: number;
  updatedAt: string | null;
};

export type GitAutoCommitResult = {
  outcome: "committed" | "no-op" | "skipped" | "failed" | "needs-review";
  reason: string;
  commitId: string | null;
  pathCount: number | null;
  retryable: boolean;
  workspaceGeneration?: number;
  occurredAt?: string;
};

export type GitAutoCommitSnapshot = {
  available: boolean;
  experimentalOptIn: boolean;
  repository: boolean;
  workspacePolicy: GitAutoCommitWorkspacePolicy | null;
  effectiveEnabled: boolean;
  runtime: {
    state: "disabled" | "idle" | "waiting" | "running";
    nextEligibleAt: string | null;
    lastResult: GitAutoCommitResult | null;
  } | null;
};

export type WorkspaceChangedEvent = {
  rootPath: string;
  eventType: string;
  path: string | null;
  /** All paths coalesced in the watcher debounce window. */
  paths?: string[];
  error?: string;
  recovered?: boolean;
  reason?: string;
};

export type WorkspaceWriteFileResult =
  | { ok: true; version: string | null }
  | { ok: false; kind: "conflict"; content: string; version: string | null }
  | { ok: false; kind: "not-found" | "permission-denied" | "io"; message: string };

export type AiEditReviewUpdatedEvent = {
  rootPath: string;
  request: AiEditRequest;
};

export type GitRepositoryWatchResult = {
  subscriptionId: string;
  rootPath: string;
  repository: boolean;
};

export type GitRepositoryInvalidatedEvent = {
  subscriptionId: string;
  rootPath: string;
  reason: string;
};

export type GitRepositoryWindowFocusEvent = {
  focused: boolean;
};

export type CloudProjectWindowTarget = Readonly<{ projectId: string; userId: string }>;

/** The one file a File Mode window is bound to. Main owns these paths. */
export type FileModeTarget = Readonly<{
  path: string;
  rootPath: string;
  name: string;
  tooLarge: boolean;
  sizeLimit: number;
}>;

export type LastWorkspaceResult = {
  workspaceId: string | null;
  path: string | null;
  workspace: Workspace | null;
  workspaces?: Workspace[];
  initialCloudProject?: CloudProjectWindowTarget | null;
  initialOpenPath?: string | null;
  initialFile?: FileModeTarget | null;
  error: string | null;
};

export type RecentWorkspacesResult = {
  workspaces: Workspace[];
  items?: Array<{
    workspace: Workspace;
    lastOpenedAt: string | null;
  }>;
  errors: Array<{
    path: string;
    error: string;
  }>;
  hydrated?: boolean;
};

export type ProjectAppearance = Readonly<{
  projectIdentity: string;
  icon: Readonly<{
    kind: "asset";
    assetId: string;
    mediaType: "image/png";
    updatedAt: string;
    url: string;
  }> | Readonly<{
    kind: "emoji";
    value: string;
    updatedAt: string;
  }> | null;
}>;

export type ProjectIconSelectionResult = Readonly<{
  status: "cancelled";
}> | Readonly<{
  status: "updated";
  appearance: ProjectAppearance;
}>;

export type WorkspaceOpenResult = {
  status: "opened-current" | "opened-new-window";
  workspaceId: string | null;
  path: string | null;
  workspace: Workspace | null;
  workspaces?: Workspace[];
};

/** Why a project's folder cannot be opened now, in terms a person can act on. */
export type FolderAvailability = "available" | "missing" | "disconnected" | "denied" | "not-a-folder";
/** "same-folder": the very folder, moved or renamed; "same-cloud-project": a copy linked to the same Cloud project. */
export type FolderMatch = "same-folder" | "same-cloud-project" | "different";
export type FolderCandidate = { token: string; path: string; name: string; match: FolderMatch };
export type FolderStatus = { path: string; state: FolderAvailability; suggestion?: FolderCandidate };
export type ProjectAssetPreviewKind = "html" | "md" | "csv" | "other";
export type ProjectAssetPreview = {
  name: string;
  kind: ProjectAssetPreviewKind;
  snippet: string | null;
};
export type ProjectFolderPreviews = {
  path: string;
  previews: ProjectAssetPreview[];
};
export type FolderLocateResult =
  | { status: "cancelled" | "unchanged" }
  | ({ status: "selected" } & FolderCandidate);
export type FolderRelocation = { from: string; path: string; wasShared: boolean };

export type WorkspaceAttachResult = {
  status: "attached-current" | "already-attached";
  workspaceId: string;
  path: string | null;
  workspace: Workspace | null;
  workspaces: Workspace[];
};

export type WorkspaceDetachResult = {
  status: "detached-current" | "not-attached";
  workspaceId: string;
  path: string | null;
  workspace: Workspace | null;
  workspaces: Workspace[];
};

export type MarketplaceTemplateDetail = {
  id: string; releaseId: string; name: string; description: string;
  version: string; author: string; locale: string; shareUrl: string;
  fileCount: number | null; icon: string | null; requiresSignIn: boolean;
};

export type WorkspaceCreateProjectRequest = {
  name: string;
  locationGrantId: string;
  operationId: string;
  /** Take the next free name ("CRM 2") instead of failing on a taken one. */
  numberIfTaken?: boolean;
  /** Leave this window's Project where it is and open the new one beside it. */
  openInNewWindow?: boolean;
  source: { kind: "blank" } | { kind: "template"; ref: { sourceId: "builtin"; id: "puppyone.project.getting-started"; version: 2 } } | { kind: "template"; ref: { sourceId: "marketplace"; id: string; releaseId: string } };
  locale: string;
};

export type ProjectInitializationReceipt = {
  operationId: string;
  outcome: "committed";
  path: string;
  name: string;
  createdPaths: string[];
  initialOpenPath: string | null;
  template: { sourceId: string; id: string; version: number | string; releaseId?: string; digest: string; resolvedLocale: string } | null;
};

export type WorkspaceCreateProjectResult = {
  initialization: ProjectInitializationReceipt;
  opening: { status: "opened"; result: WorkspaceOpenResult } | { status: "failed"; message: string };
};

export type WorkspaceProjectLocationGrant = {
  grantId: string;
  path: string;
};

export type WorkspaceImportSourceRequest = {
  provider: string;
  taskId: string;
  selection?: { repositoryUrl?: string; connectionId?: string; resourceId?: string };
  locationGrantId?: string | null;
};

/** Import publication and workspace opening are separate outcomes. */
export type WorkspaceImportSourceResult = {
  project: { path: string; name: string; provider: string };
  opening: WorkspaceCreateProjectResult["opening"];
};

export type WorkspaceImportResource = ImportResource;
export type WorkspaceImportResourcePage = ImportResourcePage;
export type WorkspaceImportProgress = ImportProgress & { taskId: string };

/** A folder another app (Obsidian, VS Code, Cursor, Typora) already records. */
export type WorkspaceAppFolder = {
  path: string;
  name: string;
  lastUsedAt: number | null;
  /** Already listed on the Homepage. */
  added: boolean;
};

export type WorkspaceCreateEntryKind = "file" | "folder";

export type WorkspaceCreateEntryRequest = {
  rootPath: string;
  parentPath: string | null;
  name: string;
  kind: WorkspaceCreateEntryKind;
  content?: string;
};

export type WorkspaceCreateEntryResult = {
  path: string;
};

export type WorkspaceInstantiateTemplateRequest = {
  rootPath: string;
  parentPath: string | null;
  name: string;
  templateId: "slides.default";
};

export type WorkspaceInstantiateTemplateResult = {
  rootPath: string;
  openPath: string;
  createdPaths: string[];
  template: { id: "slides.default"; version: number };
};

export type WorkspaceRenameEntryRequest = {
  rootPath: string;
  path: string;
  nextName: string;
};

export type WorkspaceMoveEntryRequest = {
  rootPath: string;
  fromPath: string;
  toPath: string;
};

export type WorkspaceCopyEntryRequest = {
  rootPath: string;
  fromPath: string;
  targetFolderPath: string | null;
  preferredName?: string;
  forceDuplicateName?: boolean;
};

export type WorkspaceCopyEntryBetweenRootsRequest = Omit<WorkspaceCopyEntryRequest, "rootPath"> & {
  sourceRootPath: string;
  targetRootPath: string;
};

export type WorkspaceImportEntriesRequest = {
  /** Optional basename for one file; native imports still reject existing destinations. */
  preferredName?: string;
  rootPath: string;
  targetFolderPath: string | null;
  files: File[];
};

export type WorkspaceImportEntriesResult = {
  paths: string[];
};

export type WorkspaceDeleteEntryRequest = {
  rootPath: string;
  path: string;
};

export type WorkspaceRevealEntryRequest = {
  rootPath: string;
  path: string;
};

export type WorkspaceConvertOfficeDocumentToDocxRequest = {
  rootPath: string;
  path: string;
  requestId: string;
};

export type WorkspaceCancelOfficeDocumentToDocxRequest = {
  requestId: string;
};

export type WorkspaceCancelOfficeDocumentToDocxResult = {
  cancelled: boolean;
};

export type WorkspaceConvertOfficeDocumentToDocxResult = {
  bytes: ArrayBuffer;
  warnings?: string[];
};

export type WorkspaceOpenEntryExternalRequest = {
  rootPath: string;
  path: string;
};

export type DesktopStoredCloudSession = {
  expires_in: number;
  expires_at: number;
  user_id: string;
  user_email: string;
  api_base_url: string;
  session_generation: string;
  status: DesktopCloudAuthStatus;
};

export type DesktopCloudAuthStatus =
  | "restoring"
  | "signing-in"
  | "authenticated"
  | "refreshing"
  | "offline-authenticated"
  | "signing-out"
  | "expired"
  | "signed-out";

export type DesktopCloudAuthStateSnapshot = {
  status: DesktopCloudAuthStatus;
  session: DesktopStoredCloudSession | null;
};

export type DesktopCloudIpcEnvelope<T> =
  | { transport: "puppyone-cloud-ipc-v1"; ok: true; data: T }
  | {
      transport: "puppyone-cloud-ipc-v1";
      ok: false;
      error: { message: string; status?: number; code?: string };
    };

export type PuppyoneBackendService = "puppyone" | "github" | "custom";

export type PuppyoneWorkspaceConfig = {
  version: 3;
  sync: {
    sourceOfTruth: {
      service: PuppyoneBackendService;
      remote: string | null;
      branch: string | null;
    };
  };
  git: {
    primaryRemote: string | null;
    watchedBranch: string | null;
  };
  backup: {
    enabled: boolean;
    service: PuppyoneBackendService;
    remote: string | null;
    branch: string | null;
  };
  updatedAt?: string;
};

export type DesktopThemeTarget = "application" | "typography" | "markdown" | "csv";
export type DesktopThemeColorMode = "light" | "dark";
export type DesktopThemeFirstPaint = Readonly<{
  background: string;
  colorScheme: DesktopThemeColorMode;
}>;
export type DesktopThemeDefinition = Readonly<{
  id: string;
  name: string;
  version: string;
  author?: string;
  contractVersion?: number;
  compatibleRootThemeIds?: readonly string[];
  modes: readonly DesktopThemeColorMode[];
  targets: readonly DesktopThemeTarget[];
  source: "local-css" | "local-package";
  compiledCss: Readonly<Partial<Record<DesktopThemeTarget, string>>>;
  firstPaint?: Readonly<Partial<Record<DesktopThemeColorMode, DesktopThemeFirstPaint>>>;
}>;
export type DesktopThemeDiagnostic = Readonly<{
  source: string;
  message: string;
}>;
export type DesktopThemeSnapshot = Readonly<{
  themes: readonly DesktopThemeDefinition[];
  diagnostics: readonly DesktopThemeDiagnostic[];
}>;
export type DesktopThemeMenuState = Readonly<{
  pack: string;
  requiredTargets?: readonly DesktopThemeTarget[];
  themes: readonly Readonly<{
    id: string;
    name: string;
    targets: readonly DesktopThemeTarget[];
  }>[];
}>;

declare global {
  interface Window {
    puppyoneDesktop?: {
      mermaid?: {
        render: (request: { id: string; source: string; config: import("mermaid").MermaidConfig }) => Promise<{
          ok: boolean; svg?: string; error?: string;
          timings?: { engineMs: number; fontMs: number; renderMs: number; queueMs: number; hostMs: number };
        }>;
        cancel: (id: string) => Promise<void>;
      };
      connectAgentSession: (request: import("../../shared/session-transport/types").AgentConnectionRequest) => Promise<import("../../shared/session-transport/types").SessionConnectionResult>;
      terminateItemExecution: import("../../shared/item-host-contract/lifecycle").ItemLifecyclePort["terminateItemExecution"];
      retryItemExecutionCleanup: import("../../shared/item-host-contract/lifecycle").ItemLifecyclePort["retryItemExecutionCleanup"];
      listItemExecutions: import("../../shared/item-host-contract/lifecycle").ItemLifecyclePort["listItemExecutions"];
      openItemExecutionManager: () => Promise<void>;
      connectTerminalSession: (request: import("../../shared/session-transport/types").TerminalConnectionRequest) => Promise<import("../../shared/session-transport/types").SessionConnectionResult>;
      onSessionRuntimeFailure: (listener: (failure: import("../../shared/session-transport/types").SessionRuntimeFailure) => void) => () => void;
      getWindowChromeState: () => Promise<{ fullScreen: boolean; maximized: boolean }>;
      setWindowChromeProfile: (request: {
        titlebar: string;
      }) => Promise<{
        applied: boolean;
        customControls?: boolean;
      }>;
      performWindowAction: (request: {
        action: "minimize" | "toggle-maximize" | "close";
      }) => Promise<{ applied: boolean }>;
      onWindowChromeStateChanged: (
        callback: (state: { fullScreen: boolean }) => void,
      ) => () => void;
      setWindowBackground: (request: {
        background: string;
        titlebarBackground?: string;
        themeSource: "system" | "light" | "dark";
      }) => void;
      themes: {
        list: () => Promise<DesktopThemeSnapshot>;
        openDirectory: () => Promise<{ opened: true }>;
        create: () => Promise<{ created: true; themeId: string }>;
        syncNativeMenu: (request: DesktopThemeMenuState) => Promise<{ synced: true }>;
        onSelectionRequested: (
          callback: (request: { kind: "pack"; themeId: string }) => void,
        ) => () => void;
      };
      /** Fires when the native application menu asks this window to open Settings. */
      onSettingsRequested?: (callback: () => void) => () => void;
      setWindowMinimumWidth: (request: { width: number }) => Promise<{
        applied: boolean;
        width?: number;
      }>;
      capturePanePreview: (request: {
        x: number;
        y: number;
        width: number;
        height: number;
      }) => Promise<{
        dataUrl: string;
        width: number;
        height: number;
      } | null>;
      setNativeSurfaceOccluded: (request: { occluded: boolean }) => void;
      setNativeSurfacePointerPassthrough: (request: { active: boolean }) => void;
      setNativeSurfacePointerRoutingRegions: (request: {
        regions: Array<{ id?: number; cursor?: "col-resize" | "row-resize"; x: number; y: number; width: number; height: number }>;
      }) => void;
      onNativeSurfacePointerHover: (callback: (state: { regionId: number | null }) => void) => () => void;
      getBuildInfo: () => Promise<DesktopBuildInfo>;
      getPlatformCapabilities: () => Promise<DesktopPlatformCapabilities>;
      getTelemetryState: () => Promise<DesktopTelemetryState>;
      getTelemetryDisclosure: () => Promise<DesktopTelemetryDisclosure>;
      markTelemetryNoticeSeen: () => Promise<DesktopTelemetryState>;
      setTelemetryLevel: (request: { level: DesktopTelemetryLevel }) => Promise<DesktopTelemetryState>;
      resetTelemetryIdentity: () => Promise<DesktopTelemetryState>;
      onTelemetryStateChanged: (
        callback: (state: DesktopTelemetryState) => void,
      ) => () => void;
      getLocalizationBootstrap: () => Promise<LocaleState>;
      setLanguagePreference: (preference: AppLanguagePreference) => Promise<LocaleState>;
      onLocaleChanged: (callback: (state: LocaleState) => void) => () => void;
      setMarkdownFormatShortcutsActive: (request: { active: boolean }) => void;
      onMarkdownFormatShortcut: (
        callback: (payload: { type: "strong" | "emphasis" | "underline" | "strike" }) => void,
      ) => () => void;
      onDocumentSessionFlushRequested: (
        callback: (request: {
          requestId: string;
          reason: "app-close" | "git-auto-commit";
          discard: boolean;
        }) => void | Promise<void>,
      ) => () => void;
      onDocumentSessionCloseCancelled: (
        callback: (request: { requestId: string }) => void,
      ) => () => void;
      getGitAutoCommitSettings?: (request?: {
        rootPath?: string;
      }) => Promise<GitAutoCommitSnapshot>;
      setGitAutoCommitExperimentalOptIn?: (request: {
        enabled: boolean;
      }) => Promise<GitAutoCommitSnapshot>;
      setGitAutoCommitWorkspacePolicy?: (request: {
        rootPath: string;
        enabled?: boolean;
        minimumIntervalMs?: number;
      }) => Promise<GitAutoCommitSnapshot>;
      onGitAutoCommitStateChanged?: (
        callback: (snapshot: GitAutoCommitSnapshot) => void,
      ) => () => void;
      readCloudSession: () => Promise<DesktopStoredCloudSession | null>;
      readCloudAuthState: () => Promise<DesktopCloudAuthStateSnapshot>;
      restoreCloudSession: (request: {
        apiBaseUrl?: string | null;
      }) => Promise<DesktopStoredCloudSession | null>;
      startCloudOAuth: (request: {
        apiBaseUrl: string;
        provider?: "google" | "github";
      }) => Promise<{ ok: boolean }>;
      clearCloudSession: () => Promise<void>;
      onCloudSessionChanged: (
        callback: (session: DesktopStoredCloudSession | null) => void,
      ) => () => void;
      onCloudAuthStateChanged: (
        callback: (state: DesktopCloudAuthStateSnapshot) => void,
      ) => () => void;
      onCloudAuthError: (
        callback: (payload: { message?: string; code?: string; reason?: string }) => void,
      ) => () => void;
      requestCloudApi: (request: {
        apiBaseUrl: string;
        path: string;
        method?: string;
        headers?: Record<string, string>;
        body?: string;
      }) => Promise<DesktopCloudIpcEnvelope<unknown>>;
      cancelCloudSessionApi?: (requestId: string) => Promise<void>;
      requestCloudSessionApi: (request: {
        requestId?: string;
        apiBaseUrl: string;
        expectedSession: { userId: string; generation: string };
        path: string;
        method?: string;
        headers?: Record<string, string>;
        body?: string;
      }) => Promise<DesktopCloudIpcEnvelope<unknown>>;
      listHostDevices: (expectedSession: HostSession) => Promise<{ devices: HostCatalogDevice[] }>;
      registerHostFolder: (request: { rootPath: string; writable?: boolean; expectedSession?: HostSession }) => Promise<
        { deviceId: string; folderId: string } | { cancelled: true }>;
      connectHostDevice: (expectedSession: HostSession) => Promise<{ deviceId: string | null; paused?: boolean }>;
      disconnectHostDevice: () => Promise<{ disconnected: true }>;
      removeHostFolder: (request: { deviceId: string; folderId: string;
        expectedSession: HostSession }) => Promise<{ removed: boolean } | { cancelled: true }>;
      updateHostFolder: (request: { deviceId: string; folderId: string; name: string; writable: boolean;
        expectedRevision: number; expectedSession: HostSession }) => Promise<{ id: string; revision: number } | { cancelled: true }>;
      revokeHostDevice: (request: { deviceId: string; expectedSession: HostSession }) => Promise<
        { revoked: boolean } | { cancelled: true }>;
      getHostStatus: () => Promise<HostSharingStatus>;
      setHostSharingPaused: (request: { paused: boolean; expectedSession: HostSession }) => Promise<{ paused: boolean }>;
      getHostAutostart?: () => Promise<{ supported: boolean; enabled: boolean }>;
      setHostAutostart?: (request: { enabled: boolean }) => Promise<{ supported: boolean; enabled: boolean }>;
      onHostStatus: (callback: (status: HostSharingStatus) => void) => () => void;
      requestHostFolder: <T>(request: { folderId: string; operation: HostFileOperation;
        expectedSession: HostSession }) => Promise<HostFolderResult<T>>;
      watchHostFolder: (request: { id: string; folderId: string; expectedSession: HostSession }) => Promise<{ id: string }>;
      stopHostFolderWatch: (request: { id: string }) => Promise<void>;
      onHostFolderEvent: (callback: (event: HostFolderEvent) => void) => () => void;
      listRecentHostFolders: (expectedSession: HostSession) => Promise<{ folders: RecentHostFolder[];
        lastActive: RecentHostFolder | null }>;
      recordRecentHostFolder: (request: { deviceId: string; folderId: string; name: string; hostName: string;
        writable: boolean; expectedSession: HostSession }) => Promise<RecentHostFolder>;
      closeRecentHostFolder: (request: { expectedSession: HostSession }) => Promise<boolean>;
      forgetRecentHostFolder: (request: { folderId: string; expectedSession: HostSession }) => Promise<boolean>;
      setHostExecution: (request: { deviceId: string; folderId: string; terminal: boolean; git: boolean; agent: boolean;
        expectedRevision: number; expectedSession: HostSession }) => Promise<{ id: string; revision: number } | { cancelled: true }>;
      stopRemoteHostSessions: () => Promise<{ stopped: true }>;
      openHostTerminal: (request: { id: string; folderId: string; kind: "shell" | "agent"; launcher: HostLauncher;
        cols: number; rows: number; expectedSession: HostSession }) => Promise<{ id: string }>;
      writeHostTerminal: (request: { id: string; data: string }) => Promise<boolean>;
      resizeHostTerminal: (request: { id: string; cols: number; rows: number }) => Promise<boolean>;
      interruptHostTerminal: (request: { id: string }) => Promise<boolean>;
      closeHostTerminal: (request: { id: string }) => Promise<boolean>;
      onHostTerminalEvent: (callback: (event: HostTerminalEvent) => void) => () => void;
      cloudInitializationGetState: (request: CloudInitializationIdentityRequest) => Promise<CloudInitializationResult>;
      cloudInitializationStart: (request: CloudInitializationStartRequest) => Promise<CloudInitializationResult>;
      cloudInitializationCleanup: (request: CloudInitializationCleanupRequest) => Promise<CloudInitializationResult>;
      onCloudInitializationProgress: (callback: (progress: CloudInitializationProgress) => void) => () => void;
      cloudGitConnectProject: (request: CloudGitConnectRequest) => Promise<CloudGitConnectResult>;
      cloudGitAbandonConnect: (request: CloudGitConnectAbandonRequest) => Promise<CloudGitConnectResult>;
      listCloudAccessPointDirectory: (request: {
        accessKey: string;
        path?: string;
        userEmail?: string | null;
        remoteUrl?: string | null;
        apiBaseUrl?: string | null;
      }) => Promise<{
        path: string;
        entries: Array<{
          name: string;
          path: string;
          type: string;
          content_hash?: string | null;
          size_bytes?: number | null;
          mime_type?: string | null;
          children_count?: number | null;
          integrity_status?: "ok" | "damaged" | "unknown";
        }>;
        head_commit_id?: string;
      }>;
      getCloudAccessPointSemantics: (request: {
        accessKey: string;
        userEmail?: string | null;
        remoteUrl?: string | null;
        apiBaseUrl?: string | null;
      }) => Promise<{
        project_id?: string;
        scope?: {
          id?: string;
          project_id?: string;
          repo_id?: string;
          repo_kind?: string;
          repo_ref?: string;
          path?: string;
          mode?: string;
          exclude?: string[];
        };
      }>;
      openExternalUrl: (href: string) => Promise<{ ok: boolean }>;
      onFileModeFileChanged: (callback: () => void) => () => void;
      submitFeedback: (request: {
        message: string;
        email: string;
        locale?: string;
        screenshot?: {
          bytes: ArrayBuffer;
          mimeType: "image/jpeg" | "image/png" | "image/webp";
        };
      }) => Promise<{ ok: true }>;
      markdownWebEmbed: {
        create: (request: {
          href: string;
          bounds?: { x: number; y: number; width: number; height: number };
          capability: {
            editorViewId: string;
            workspaceId: string;
            documentPath: string;
            documentRevision: string;
            purpose: "web-embed";
            executionSessionId?: string;
          };
        }) => Promise<{ id: string; href?: string; visible?: boolean }>;
        setBounds: (request: {
          id: string;
          bounds: { x: number; y: number; width: number; height: number };
        }) => Promise<{ ok?: boolean; visible?: boolean } | void>;
        destroy: (request: { id: string }) => Promise<{ ok?: boolean } | void>;
      };
      getRestoringProject: () => Promise<{ kind: "local"; path: string } | { kind: "cloud"; projectId: string } | null>;
      getInitialWorkspace: () => Promise<LastWorkspaceResult>;
      getLastWorkspace: () => Promise<LastWorkspaceResult>;
      getRecentWorkspaces: () => Promise<RecentWorkspacesResult>;
      hydrateRecentWorkspaces: () => Promise<RecentWorkspacesResult>;
      projectAppearance: {
        list: (request: { projectIdentities: string[] }) => Promise<ProjectAppearance[]>;
        chooseIcon: (request: {
          projectIdentity: string;
        }) => Promise<ProjectIconSelectionResult>;
        resetIcon: (request: { projectIdentity: string }) => Promise<ProjectAppearance>;
        setEmoji: (request: {
          projectIdentity: string;
          emoji: string;
        }) => Promise<ProjectAppearance>;
        onChanged: (callback: (appearance: ProjectAppearance) => void) => () => void;
      };
      localComputers?: LocalComputersBridge;
      removeRecentWorkspace: (folderPath: string) => Promise<{
        ok: true;
        removed: true;
        path: string;
      }>;
      renameRecentWorkspace: (request: {
        folderPath: string;
        name: string;
      }) => Promise<{
        ok: true;
        renamed: true;
        path: string;
        name: string;
      }>;
      forgetLastWorkspace: () => Promise<void>;
      showHomepage: () => Promise<{ ok: boolean }>;
      readProjectSessions: () => Promise<import("../../shared/project-session-contract/types").ProjectSessionSnapshot>;
      onWorkspaceOpenRequested: (callback: (request: { rootPath: string }) => void) => () => void;
      onProjectSessionsChanged: (callback: (snapshot: import("../../shared/project-session-contract/types").ProjectSessionSnapshot) => void) => () => void;
      openWorkspaceInCurrentWindow: (folderPath: string) => Promise<WorkspaceOpenResult>;
      openWorkspaceInNewWindow: (folderPath: string) => Promise<WorkspaceOpenResult>;
      openCloudProjectInNewWindow: (target: CloudProjectWindowTarget) => Promise<{ ok: boolean }>;
      openDroppedWorkspaceInCurrentWindow: (folder: File) => Promise<WorkspaceOpenResult>;
      selectFolder: () => Promise<WorkspaceOpenResult | null>;
      selectFolderToAttach: () => Promise<WorkspaceAttachResult | null>;
      attachFolder: (folderPath: string) => Promise<WorkspaceAttachResult>;
      detachFolder: (folderPath: string) => Promise<WorkspaceDetachResult>;
      /** Whether each known project folder can be opened now; a renamed one comes with where it is. */
      getFolderStatus: (paths: readonly string[]) => Promise<FolderStatus[]>;
      /** Up to three top-level files from each recent project folder, sorted HTML > MD > CSV > other. */
      getProjectPreviews: (paths: readonly string[]) => Promise<ProjectFolderPreviews[]>;
      /** The person points at where a project's folder is now, in the system dialog. */
      locateFolder: (folderPath: string) => Promise<FolderLocateResult>;
      /** Use a confirmed new place for the project from now on. */
      relocateFolder: (token: string) => Promise<FolderRelocation>;
      selectFolderInNewWindow: () => Promise<WorkspaceOpenResult | null>;
      selectLocalProjectLocation: () => Promise<WorkspaceProjectLocationGrant | null>;
      getDefaultLocalProjectLocation: () => Promise<WorkspaceProjectLocationGrant | null>;
      resolveTemplateLink: (request: { url: string; locale: string }) => Promise<MarketplaceTemplateDetail>;
      /** `copied` marks a link found in the clipboard rather than sent by the store. */
      readTemplateImportIntent: () => Promise<{ id: string; url: string; copied?: boolean } | null>;
      acknowledgeTemplateImportIntent: (id: string) => Promise<void>;
      /** Looks once for a copied store link; true when one is now waiting to be read. */
      claimCopiedTemplateLink: () => Promise<boolean>;
      onTemplateImportRequested: (callback: () => void) => () => void;
      createLocalProject: (
        request: WorkspaceCreateProjectRequest,
      ) => Promise<WorkspaceCreateProjectResult>;
      connectImportSource: (request: { provider: string }) => Promise<{ connectionId: string }>;
      listImportResources: (request: { provider: string; connectionId: string; parentId?: string | null; cursor?: string | null }) => Promise<WorkspaceImportResourcePage>;
      listAppFolders: (app: string) => Promise<{ folders: WorkspaceAppFolder[] }>;
      addAppFolders: (request: { app: string; paths: string[] }) => Promise<{ added: number }>;
      importSource: (request: WorkspaceImportSourceRequest) => Promise<WorkspaceImportSourceResult | null>;
      cancelImportSource: (request: { taskId: string }) => Promise<{ cancelled: boolean }>;
      onImportSourceProgress: (listener: (progress: WorkspaceImportProgress) => void) => () => void;
      getPathForFile: (file: File) => string;
      resourceDragSessionSupported: boolean;
      previewResourceDrag: () => Promise<import("../platform/resourceDragSession").ResourceDragPreview | null>;
      claimResourceDrop: (request: {
        files: File[];
        intent: import("../platform/resourceDragSession").ResourceDropIntent;
        targetResource?: string;
      }) => Promise<{ entries: import("@puppyone/shared-ui").ExplorerReferenceDragEntry[] } | null>;
      inspectResourceDrop: (request: { files: File[] }) => Promise<{
        entries: Array<{ path: string; name: string; entryType: "file" | "directory" }>;
      }>;
      onResourceDragState: (listener: (state: import("../platform/resourceDragSession").ResourceDragState) => void) => () => void;
      startResourceDrag: (request: { resources: string[] }) => Promise<boolean>;
      startProjectRootDrag: (request: { path: string }) => Promise<boolean>;
      resolveResourceReferences: (request: { resources: string[]; rootPath?: string; sourceWorkspaceId?: string }) => Promise<Array<{
        resourceUri: string;
        folderId: string;
        workspaceRoot: string;
        workspaceName: string;
        relativePath: string;
        absolutePath: string;
        entryType: "file" | "directory";
      }>>;
      stageAgentAttachments: (request: import("../../shared/agent-contract/types").AgentReferenceStageBridgeRequest) => Promise<import("../../shared/agent-contract/types").AgentDraftReference[]>;
      revokeAgentAttachments: (request: {
        rootPath: string;
        tokens: string[];
      }) => Promise<{ revoked: number }>;
      resolveAgentWorkspaceReferences: (request: {
        rootPath: string;
        paths: string[];
      }) => Promise<import("../../shared/agent-contract/types").AgentDraftReference[]>;
      pickAgentWorkspaceReferences: (request: {
        rootPath: string;
      }) => Promise<import("../../shared/agent-contract/types").AgentDraftReference[]>;
      listFolderChildren: (request: {
        rootPath: string;
        folderPath: string | null;
      }) => Promise<DataNode[]>;
      resolveNode: (request: {
        rootPath: string;
        path: string;
      }) => Promise<DataNode>;
      readFile: (request: {
        rootPath: string;
        path: string;
      }) => Promise<FileContent>;
      getFileUrl: (request: {
        rootPath: string;
        path: string;
        purpose?: "file-preview" | "markdown-asset";
        expectedVersion?: string;
      }) => Promise<{ url: string }>;
      revokeFileUrl: (request: { url: string }) => Promise<{ revoked: boolean }>;
      createPreviewDocument: (request: { rootPath: string; path: string; content: string; interactive?: boolean; offline?: boolean }) => Promise<{ url: string }>;
      createSandboxedPreviewDocument: (request: { content: string; interactive?: boolean }) => Promise<{ url: string }>;
      revokeSandboxedPreviewDocument: (request: { url: string }) => Promise<{ revoked: boolean }>;
      openDatabasePreview: import("../platform/databasePreviewClient").DatabaseBridge["openDatabasePreview"];
      readDatabasePreviewPage: import("../platform/databasePreviewClient").DatabaseBridge["readDatabasePreviewPage"];
      closeDatabasePreview: import("../platform/databasePreviewClient").DatabaseBridge["closeDatabasePreview"];
      openCloudDatabasePreview: import("../platform/cloudNativePreviewClient").CloudNativePreviewBridge["openCloudDatabasePreview"];
      readCloudDatabasePreviewPage: import("../platform/cloudNativePreviewClient").CloudNativePreviewBridge["readCloudDatabasePreviewPage"];
      closeCloudNativePreview: import("../platform/cloudNativePreviewClient").CloudNativePreviewBridge["closeCloudNativePreview"];
      convertCloudOfficeDocument: import("../platform/cloudNativePreviewClient").CloudNativePreviewBridge["convertCloudOfficeDocument"];
      watchCloudWorkspace: (request: { id: string; apiBaseUrl: string; projectId: string; generation: string;
        expectedSession: { userId: string; generation: string } }) => Promise<{ id: string }>;
      stopCloudWorkspaceWatch: (request: { id: string }) => Promise<void>;
      /** `paths` are workspace-relative hints; absent means the changed scope is unknown. */
      onCloudWorkspaceEvent: (callback: (event: { id: string; type: "change" | "reconnecting" | "unavailable"; generation?: string; paths?: string[]; message?: string }) => void) => () => void;
      retainCloudPreviewResource: (request: import("../platform/cloudNativePreviewClient").CloudPreviewSource) => Promise<{ url: string }>;
      revokeCloudPreviewResource: (request: { url: string }) => Promise<void>;
      convertOfficeDocumentToDocx: (
        request: WorkspaceConvertOfficeDocumentToDocxRequest,
      ) => Promise<WorkspaceConvertOfficeDocumentToDocxResult>;
      cancelOfficeDocumentToDocxConversion: (
        request: WorkspaceCancelOfficeDocumentToDocxRequest,
      ) => Promise<WorkspaceCancelOfficeDocumentToDocxResult>;
      writeFile: (request: {
        rootPath: string;
        path: string;
        content: string;
        expectedVersion?: string | null;
      }) => Promise<WorkspaceWriteFileResult>;
      createEntry: (request: WorkspaceCreateEntryRequest) => Promise<WorkspaceCreateEntryResult>;
      instantiateTemplate: (
        request: WorkspaceInstantiateTemplateRequest,
      ) => Promise<WorkspaceInstantiateTemplateResult>;
      renameEntry: (request: WorkspaceRenameEntryRequest) => Promise<WorkspaceCreateEntryResult>;
      moveEntry: (request: WorkspaceMoveEntryRequest) => Promise<WorkspaceCreateEntryResult>;
      copyEntry: (request: WorkspaceCopyEntryRequest) => Promise<WorkspaceCreateEntryResult>;
      copyEntryBetweenRoots: (
        request: WorkspaceCopyEntryBetweenRootsRequest,
      ) => Promise<WorkspaceCreateEntryResult>;
      importEntries: (request: WorkspaceImportEntriesRequest) => Promise<WorkspaceImportEntriesResult>;
      deleteEntry: (request: WorkspaceDeleteEntryRequest) => Promise<WorkspaceCreateEntryResult>;
      revealEntryInFinder: (request: WorkspaceRevealEntryRequest) => Promise<{ ok: boolean }>;
      openEntryExternal: (request: WorkspaceOpenEntryExternalRequest) => Promise<{ ok: boolean; cancelled?: boolean }>;
      startAppPreview: (request: {
        rootPath: string;
        path: string;
      }) => Promise<AppPreviewResult>;
      restartAppPreview: (request: {
        rootPath: string;
        path: string;
      }) => Promise<AppPreviewResult>;
      stopAppPreview: (request: {
        rootPath: string;
        path: string;
      }) => Promise<AppPreviewResult>;
      getAppPreviewLogs: (request: {
        rootPath: string;
        path: string;
      }) => Promise<string>;
      openAppPreviewExternal: (request: {
        rootPath: string;
        path: string;
      }) => Promise<{ ok: boolean }>;
      onAppPreviewRuntimeState: (
        callback: (state: AppPreviewResult & { rootPath: string }) => void,
      ) => () => void;
      watchWorkspace: (
        rootPath: string,
        callback: (event: WorkspaceChangedEvent) => void,
      ) => {
        stop: () => void;
        ready: Promise<{ subscriptionId: string | null; rootPath: string }>;
      };
      startGitRepositoryWatch: (request: {
        rootPath: string;
      }) => Promise<GitRepositoryWatchResult>;
      stopGitRepositoryWatch: (request: {
        subscriptionId: string;
      }) => Promise<{ ok: boolean }>;
      onGitRepositoryInvalidated: (
        callback: (event: GitRepositoryInvalidatedEvent) => void,
      ) => () => void;
      onGitRepositoryWindowFocus?: (
        callback: (event: GitRepositoryWindowFocusEvent) => void,
      ) => () => void;
      getLatestAiEditReviewRequest: (request: {
        rootPath: string;
      }) => Promise<AiEditRequest | null>;
      onAiEditReviewUpdated: (
        callback: (event: AiEditReviewUpdatedEvent) => void,
      ) => () => void;
      getPublishScope?: (request: {
        rootPath: string;
        path?: string;
      }) => Promise<WorkspacePublishScope>;
      getGitStatus: (request: {
        rootPath: string;
        requestId?: string;
      }) => Promise<GitStatusSnapshot>;
      cancelGitStatus?: (request: {
        requestId: string;
      }) => Promise<{ ok: boolean }>;
      getGitBranchGraph?: (request: {
        rootPath: string;
        requestId?: string;
      }) => Promise<GitBranchGraphSnapshot>;
      cancelGitBranchGraph?: (request: {
        requestId: string;
      }) => Promise<{ ok: boolean }>;
      initGitRepository: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      removeGitRemote: (request: {
        rootPath: string;
        remoteName?: string;
        expectedRemotes?: GitRemoteSummary[];
      }) => Promise<GitStatusSnapshot>;
      readPuppyoneConfig: (request: {
        rootPath: string;
      }) => Promise<PuppyoneWorkspaceConfig>;
      writePuppyoneConfig: (request: {
        rootPath: string;
        config: PuppyoneWorkspaceConfig;
      }) => Promise<PuppyoneWorkspaceConfig>;
      getGitCommitDetail: (request: {
        rootPath: string;
        commitId: string;
      }) => Promise<GitCommitDetail>;
      getGitFileDiff: (request: {
        rootPath: string;
        path: string;
        scope: GitWorkingDiffScope;
        requestId?: string;
        sessionId?: string;
      }) => Promise<GitCommitDetail>;
      cancelGitFileDiff?: (request: {
        requestId: string;
        sessionId: string;
      }) => Promise<{ ok: boolean }>;
      readGitDiffResource: (request: {
        handle: string;
        sessionId: string;
        selectionIdentity: string;
        revisionIdentity: string;
        offset: number;
        length: number;
      }) => Promise<{
        bytes: Uint8Array;
        offset: number;
        size: number;
        done: boolean;
        selectionIdentity: string;
        revisionIdentity: string;
      }>;
      releaseGitDiffResources: (request: {
        sessionId: string;
      }) => Promise<{ ok: boolean }>;
      stageGitPaths: (request: {
        rootPath: string;
        paths: string[];
      }) => Promise<GitStatusSnapshot>;
      stageAllGitChanges: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      unstageGitPaths: (request: {
        rootPath: string;
        paths: string[];
      }) => Promise<GitStatusSnapshot>;
      unstageAllGitChanges: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      discardGitPaths: (request: {
        rootPath: string;
        paths: string[];
      }) => Promise<GitStatusSnapshot>;
      discardAllGitChanges: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      commitGit: (request: {
        rootPath: string;
        message: string;
        allowEmpty?: boolean;
        authorName?: string;
        authorEmail?: string;
      }) => Promise<GitStatusSnapshot>;
      stashGitChanges: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      continueGitOperation: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      abortGitOperation: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      checkoutGitBranch: (request: {
        rootPath: string;
        branchName: string;
        remote: boolean;
      }) => Promise<GitStatusSnapshot>;
      stashAndCheckoutGitBranch: (request: {
        rootPath: string;
        branchName: string;
        remote: boolean;
      }) => Promise<GitStatusSnapshot>;
      commitAndCheckoutGitBranch: (request: {
        rootPath: string;
        branchName: string;
        remote: boolean;
      }) => Promise<GitStatusSnapshot>;
      createGitBranch: (request: {
        rootPath: string;
        branchName: string;
      }) => Promise<GitStatusSnapshot>;
      fetchGit: (request: {
        rootPath: string;
        remoteName?: string;
      }) => Promise<GitStatusSnapshot>;
      pullGit: (request: {
        rootPath: string;
        showNativeErrorDialog?: boolean;
      }) => Promise<GitStatusSnapshot>;
      pushGit: (request: {
        rootPath: string;
        showNativeErrorDialog?: boolean;
      }) => Promise<GitStatusSnapshot>;
      pushGitCommitToRemote: (request: {
        rootPath: string;
        remoteName: string;
        destinationBranch: string;
        expectedHeadCommitId: string;
        expectedBranch: string;
      }) => Promise<GitStatusSnapshot>;
      publishGitBranch: (request: {
        rootPath: string;
        remoteName?: string | null;
      }) => Promise<GitStatusSnapshot>;
      syncGit: (request: {
        rootPath: string;
      }) => Promise<GitStatusSnapshot>;
      getUpdateState: () => Promise<DesktopUpdateState>;
      checkForUpdates: () => Promise<DesktopUpdateState>;
      downloadUpdate: () => Promise<DesktopUpdateState>;
      updateNow: () => Promise<DesktopUpdateState>;
      installUpdate: () => Promise<DesktopUpdateState>;
      setAutomaticallyDownloadUpdates: (request: { enabled: boolean }) => Promise<DesktopUpdateState>;
      onUpdateStateChanged: (
        callback: (state: DesktopUpdateState) => void,
      ) => () => void;
      discoverAgentProviders: (request?: AgentRuntimeRequest) => Promise<AgentProviderInspection>;
      discoverLocalAgentConnections: (request?: AgentLocalConnectionsRequest) => Promise<AgentLocalConnectionsSnapshot>;
      listAgentModels: (request?: AgentModelsListRequest) => Promise<AgentModel[]>;
      readAgentAccount: (request?: AgentAccountReadRequest) => Promise<AgentAccountState | null>;
      createAgentSession: (request: AgentSessionCreateRequest) => Promise<AgentSessionSnapshot>;
      resumeAgentSession: (request: AgentSessionResumeRequest) => Promise<AgentSessionSnapshot | null>;
      openAgentSession: (request: AgentSessionOpenRequest) => Promise<AgentSessionOpenResult>;
      replayAgentSession: (request: AgentReplayRequest) => Promise<AgentSessionSnapshot>;
      attachAgentSession: (request: AgentSessionAttachRequest) => Promise<AgentSessionFeedReceipt>;
      acknowledgeAgentSession: (request: AgentSessionFeedAckRequest) => Promise<{ subscriptionId: string; streamId: string; revision: number; synchronized: boolean }>;
      readAgentSessionWatermark: (request: AgentSessionDetachRequest) => Promise<{ subscriptionId: string; streamId: string; revision: number; acknowledgedRevision: number; resyncRequired: boolean }>;
      detachAgentSession: (request: AgentSessionDetachRequest) => Promise<{ subscriptionId: string; detached: boolean }>;
      listAgentSessions: (request: AgentSessionsListRequest) => Promise<AgentSessionsListResponse>;
      forkAgentSession: (request: AgentSessionMutationRequest) => Promise<AgentSessionSnapshot>;
      archiveAgentSession: (request: AgentSessionMutationRequest) => Promise<{ sessionId: string; archived: boolean }>;
      deleteAgentSession: (request: AgentSessionMutationRequest) => Promise<{ sessionId: string; deleted: boolean; nativeDeleted: boolean }>;
      closeAgentSession: (request: AgentSessionCloseRequest) => Promise<{ sessionId: string; closed: boolean }>;
      startAgentTurn: (request: AgentTurnStartRequest) => Promise<{ sessionId: string; turnId: string }>;
      steerAgentTurn: (request: AgentTurnSteerRequest) => Promise<{
        sessionId: string;
        turnId: string;
        steered: boolean;
      }>;
      interruptAgentTurn: (request: AgentTurnInterruptRequest) => Promise<{
        sessionId: string;
        turnId: string;
        interruptRequested: boolean;
      }>;
      compactAgentSession: (request: { rootPath: string; sessionId: string }) => Promise<{ sessionId: string; compacted: boolean }>;
      resolveAgentApproval: (request: AgentApprovalResolution) => Promise<{
        sessionId: string;
        requestId: string;
        decision: AgentApprovalResolution["decision"];
      }>;
      resolveAgentQuestion: (request: AgentQuestionResolution) => Promise<{
        sessionId: string;
        requestId: string;
      }>;
      onAgentSessionFrame: (callback: (frame: AgentSessionFrame) => void) => () => void;
      viewerPacks?: {
        getSnapshot: () => Promise<import("@puppyone/shared-ui").ViewerPackSnapshot>;
        installLocal: () => Promise<
          | { canceled: true }
          | { canceled: false; pluginId: string; version: string; contentHash: string }
        >;
        disable: (request: { pluginId: string }) => Promise<{ ok: boolean; reason?: string }>;
        uninstall: (request: { pluginId: string }) => Promise<{ ok: boolean; canceled?: boolean }>;
        activate: (request: {
          pluginId: string;
          rootPath: string;
          relativePath: string;
          bounds?: { x: number; y: number; width: number; height: number };
        }) => Promise<import("@puppyone/shared-ui").ViewerPackSessionDescriptor>;
        setBounds: (request: {
          sessionId: string;
          bounds: { x: number; y: number; width: number; height: number };
        }) => Promise<{ ok: boolean }>;
        destroySession: (request: { sessionId: string }) => Promise<{ ok: boolean }>;
        onSessionState: (callback: (payload: {
          sessionId: string;
          state: {
            status: "loading" | "ready" | "error";
            message?: string;
            progress?: number;
          };
        }) => void) => () => void;
      };
      discoverLocalAgentInstallations: (request: {
        refresh?: boolean;
        requestId: string;
      }) => Promise<LocalAgentInstallationSnapshot>;
      localAgentSetup?: {
        inspect: (request: LocalAgentSetupRequest) => Promise<LocalAgentSetupSnapshot>;
        act: (request: LocalAgentSetupAction) => Promise<LocalAgentSetupActionResult>;
        release: (clientId: string) => Promise<void>;
      };
      localAgentActivation?: import("../../shared/local-agent-activation/types").LocalAgentActivationBridge;
      modelConnections?: {
        managed: (request: import("../../shared/model-connections/types").ManagedConnectionAction) => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        read: () => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        discover: () => Promise<ModelConnectionResult<ModelConnectionCandidate[]>>;
        save: (request: SaveModelConnectionRequest) => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        remove: (request: { id: string; expectedGeneration: number }) => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        refresh: (request: { id: string }) => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        verify: (request: { id: string; expectedGeneration: number; modelId: string }) => Promise<ModelConnectionResult<ModelConnectionSnapshot>>;
        subscribe: (listener: (snapshot: ModelConnectionSnapshot) => void) => () => void;
      };
      onLocalAgentInstallationProgress: (
        callback: (event: LocalAgentInstallationProgressEvent) => void,
      ) => () => void;
      onLocalAgentInstallationsChanged: (
        callback: (snapshot: LocalAgentInstallationSnapshot) => void,
      ) => () => void;
      createTerminal: (request: TerminalCreateRequest) => Promise<TerminalCreateResult | import("../../shared/project-session-contract/types").ProjectSessionFailure>;
      writeTerminal: (request: TerminalInputRequest) => void;
      resizeTerminal: (request: TerminalResizeRequest) => void;
      updateTerminalAppearance: (request: TerminalAppearanceRequest) => void;
      closeTerminal: (request: string | { id: string; instanceId?: string; projectContext?: import("../../shared/project-session-contract/types").ProjectSessionContext }) => Promise<boolean | import("../../shared/project-session-contract/types").ProjectSessionFailure>;
      onTerminalData: (callback: (event: TerminalDataEvent) => void) => () => void;
      onTerminalExit: (callback: (event: TerminalExitEvent) => void) => () => void;
      subscribeAgentActivity: () => Promise<AgentActivitySnapshot>;
      unsubscribeAgentActivity: () => void;
      onAgentActivityEvent: (callback: (event: AgentActivityEvent) => void) => () => void;
      getAgentActivityEnrollment: () => Promise<AgentActivityEnrollmentSnapshot>;
      setAgentActivityEnrollment: (request: {
        providerId: string;
        enabled: boolean;
      }) => Promise<{ enrollment: string; reason?: string }>;
    };
  }
}

export {};
