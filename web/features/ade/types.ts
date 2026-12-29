import type { WorkbenchMemberPresence } from '@/client/application/cloudComputers/types';
export type { ComputeState, SandboxFeatureInfo, WorkbenchSandboxInfo, WorkbenchMemberPresence } from '@/client/application/cloudComputers/types';
import type { LiveryFamily, LiveryStarMember } from './livery/liveryEngine';
import type { AgentRun, AgentSession, CloudImageAttachment, SessionVisibility } from '@/client/application/agent/types';
import type { AdeFilesViewMode } from '@/lib/workspacePreferences';
import type { ProjectInfo } from '@/client/application/projects/catalog';
import type { CliProviderId } from '@/client/application/cloudComputers/cli';

export type ComputerShape =
  | 'macbook'
  | 'apple2'
  | 'lisa'
  | 'mac1984'
  | 'nextcube'
  | 'imacg3'
  | 'imacg4'
  | 'macpro13'
  | 'thinkpad'
  | 'spectrum'
  | 'cray1'
  | 'alto';

export type ComputerBanner =
  | { kind: 'neutral' }
  | { kind: 'color'; color: number }
  | { kind: 'livery'; family: LiveryFamily; seed: number };

export interface ComputerIdentity {
  name?: string;
  shape: ComputerShape;
  color: number;
  banner: ComputerBanner;
}

export type SplitAxis = 'horizontal' | 'vertical';

export type PaneNode =
  | { kind: 'leaf'; sessionId: string }
  | { kind: 'split'; axis: SplitAxis; ratio: number; first: PaneNode; second: PaneNode };

export interface AdeSessionRef {
  /** Local pane/session handle inside a card. */
  id: string;
  /** Cloud Project ID (Cloud Machine). */
  projectId: string;
  /** Bound server `chat_sessions.id` once started; null on blank launcher. */
  remoteSessionId: string | null;
  /** Bound server agent surface ID if known. */
  agentId: string | null;
  /** Provider identity is independent of an optional project Agent configuration. */
  providerId?: string | null;
  /** Optional display title override or first prompt snippet. */
  title: string | null;
  /** Team visibility for blank draft or synced session. */
  visibility: SessionVisibility;
  /** Session owner user ID (for team sessions). */
  ownerUserId: string | null;
  ownerName: string | null;
  /** Latest persisted session state from passive listing (never overrides loaded live transcript). */
  lastState?: string | null;
  lastSequence?: number;
  createdAt: number;
  updatedAt: number;
}

export interface AdeCard {
  id: string;
  projectId: string;
  spaceId: string | null;
  title: string | null;
  sessions: AdeSessionRef[];
  layout: PaneNode;
  focusedSessionId: string;
  unread: boolean;
  updatedAt: number;
}

export interface SessionGroup {
  id: string;
  projectId: string;
  name: string;
  folded: boolean;
}

export type SidebarStatusPriority = 'waiting' | 'running' | 'failed' | 'unread';

export interface MachineSummary {
  count: number;
  mark: SidebarStatusPriority | null;
  running: number;
  waiting: number;
  failed: number;
  unread: number;
}

export type RightDrawerSurface =
  | 'files'
  | 'preview'
  | 'screen'
  | 'history'
  | 'access'
  | 'settings'
  | 'browser';

export type SettingsSubview = 'overview' | 'appearance';

export interface PreviewTarget {
  projectId: string;
  path: string;
  name: string;
  mimeType?: string | null;
  pathBytes?: string;
  inlineHtml?: string;
  /** A file just created to be written: it opens with editing on. */
  startEditing?: boolean;
  /** Plain project URLs may point to a directory even if the name has a suffix. */
  resolveType?: boolean;
}

export interface ActiveContext {
  generation: number;
  projectId: string | null;
  cardId: string | null;
  focusedSessionId: string | null;
}

export interface MachinePresence {
  members: WorkbenchMemberPresence[];
  starMembers: LiveryStarMember[];
  activityBuckets: number[];
  activeRuns: number;
}

export interface StagedImageAttachment {
  id: string;
  name: string;
  mimeType: CloudImageAttachment['mime_type'];
  dataBase64: string;
  previewUrl: string;
  sizeBytes: number;
}

export interface TranscriptSessionState {
  sessionId: string | null;
  runs: AgentRun[];
  loading: boolean;
  submitting: boolean;
  waking: boolean;
  resolving: string | null;
  controlError?: { runId: string; key: string; message: string } | null;
  binding?: 'restoring' | 'verified' | 'unverified';
  retryable?: boolean;
  reconnecting: boolean;
  hasEarlier: boolean;
  error: string | null;
  draft: string;
  draftVisibility: SessionVisibility;
  attachments: StagedImageAttachment[];
  model?: string | null;
  /** Hosted: `none|low|medium|high|max`; BYO: whatever the CLI model lists. */
  reasoningEffort?: string | null;
  providerKind?: 'hosted' | 'byo';
  personalAgentId?: CliProviderId | null;
  /** The message on its way while the computer wakes, before the run receipt exists. */
  pending?: { prompt: string; draft: string; at: number } | null;
}

export type AdeCreatingMachine = {
  operationId: string;
  orgId: string;
  name: string;
  shape: ComputerShape;
  color: number;
  ownerChoice: 'personal' | 'team';
  inviteCount: number;
  startedAt: number;
  /** Failure stays at the step that should be retried. */
  error: string | null;
  retryable?: boolean;
} & (
  | { phase: 'creating'; project: null; knownIds: ReadonlySet<string> }
  | { phase: 'configuring' | 'starting'; project: ProjectInfo }
);

export interface AdeNotice {
  id: string;
  message: string;
  tone: 'info' | 'success' | 'warning' | 'error';
  createdAt: number;
}

export interface CloudMachineCatalogItem {
  spaceLabel?: string;
  id: string;
  orgId: string;
  name: string;
  description?: string | null;
  visibility?: 'private' | 'org';
  updatedAt?: string;
  /** Null means the directory did not supply a usable capability list. */
  canDelete: boolean | null;
  canManage: boolean;
  canManageMembers?: boolean;
  /** `content.write`: files on this computer can be edited and saved. */
  canWrite: boolean;
  canRun: boolean;
  isTeamSpace: boolean;
  sessions: AgentSession[];
  sessionsLoaded: boolean;
  sessionsLoading: boolean;
}

export interface AdeDrawerState {
  open: boolean;
  width: number;
  surface: RightDrawerSurface;
  settingsSubview: SettingsSubview;
  filesView: AdeFilesViewMode;
  currentDir: string;
  dirHistory: string[];
  dirHistoryIndex: number;
  forwardFile: PreviewTarget | null;
  preview: PreviewTarget | null;
  browserUrl: string | null;
}
