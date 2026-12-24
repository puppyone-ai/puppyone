import type { HostConnection } from './connection';

export interface Chat { id: string; title?: string; projectId?: string; providerId?: string; updatedAt?: string; archived?: boolean; historyOnly?: boolean }
interface Project { id: string; name: string; kind?: 'chats' | 'workspace' | 'custom' }
export interface Directory { sessions: Chat[]; projects: Project[] }
interface Page { next: number; directory: Directory & { revision: string } }
export interface ProviderModel {
  id: string; displayName?: string; isDefault?: boolean;
  reasoningEfforts?: string[]; defaultReasoningEffort?: string;
}
export interface Provider {
  id: string; iconKey?: string; displayName: string; models?: string[];
  modelInfos?: ProviderModel[]; modes?: string[];
}
export interface Run {
  id: string; sessionId: string; requestId: string; state: string; prompt: string; assistantText: string;
  providerId?: string; sequence?: number; createdAt?: string; updatedAt?: string; stopRequested?: boolean;
  replyPhase?: 'streaming' | 'completed';
  errorMessage?: string; errorCode?: string;
  tools?: { callId: string; input?: Record<string, unknown>; name: string; state: string;
    media?: { mimeType: string; dataBase64: string; alt?: string }[];
    origin?: { kind?: string; approval?: unknown; sequence?: number };
    textOffset?: number; outputText?: string; isError?: boolean }[];
}

export interface RunEvent {
  runId: string;
  seq: number;
  kind: { type: 'text_delta'; delta: string }
    | { type: 'tool_started' | 'tool_updated' | 'tool_completed'; tool: NonNullable<Run['tools']>[number] }
    | { type: 'state_changed'; state: string; error_code?: string; error_message?: string }
    | { type: 'terminal' | 'reset'; run: Run }
    | { type: 'questions_updated' | 'artifact_published' };
}

export async function readDirectory(client: HostConnection): Promise<Directory> {
  let revision = '';
  let projects: Project[] = [];
  const sessions: Chat[] = [];
  for (;;) {
    const offset = sessions.length;
    let page: Page;
    try {
      page = await client.chat<Page>({ op: 'project_directory', edits: [], revision, offset });
    } catch (error) {
      if (offset || !(error instanceof Error) || error.message !== 'unsupported') throw error;
      const legacy = await client.chat<{ sessions: Chat[] }>({ op: 'list_sessions', limit: 500 });
      if (!Array.isArray(legacy.sessions)) throw new Error('invalid_response');
      return { projects: [], sessions: legacy.sessions.filter(visible) };
    }
    const { directory, next } = page;
    if (!directory.revision || directory.sessions.length > 100
      || (offset && (directory.revision !== revision || directory.projects.length || !directory.sessions.length))) {
      throw new Error('invalid_page');
    }
    if (!offset) projects = directory.projects;
    revision = directory.revision;
    sessions.push(...directory.sessions);
    if (next === 0) break;
    if (next <= offset || next !== sessions.length || next > 50000) throw new Error('invalid_cursor');
  }
  return validateDirectory(projects, sessions);
}

function validateDirectory(projects: Project[], sessions: Chat[]) {
  const ids = new Set(projects.map(project => project.id));
  const rows = sessions.filter(visible);
  if (ids.size !== projects.length || new Set(rows.map(row => row.id)).size !== rows.length
    || rows.some(row => !row.id || !row.projectId || !ids.has(row.projectId))) throw new Error('invalid_directory');
  return { projects, sessions: rows };
}

function visible(chat: Chat) {
  return !chat.archived && !chat.historyOnly;
}

export function running(run?: Run) {
  return !!run && ['running', 'queued', 'publishing'].includes(run.state);
}

export async function submit(client: HostConnection, turn: {
  sessionId?: string; requestId: string; providerId?: string; modelId?: string; effort?: string; modeId?: string;
  parts: ({ type: 'text'; text: string } | {
    type: 'attachment'; kind: 'image'; name: string; mimeType: string; dataBase64: string;
  })[];
}) {
  // Only look up the receipt after an ambiguous failure. Never re-send the turn.
  const reply = await client.chat<{ run: Run }>({ op: 'submit', turn }, turn.sessionId).catch(async error => {
    if (!['timeout', 'outcome_unknown'].includes(error.message)) throw error;
    return client.chat<{ run: Run | null }>({ op: 'receipt', request_id: turn.requestId }, turn.sessionId);
  });
  const run = reply.run;
  if (!run?.sessionId || run.requestId !== turn.requestId || (turn.sessionId && run.sessionId !== turn.sessionId)) {
    throw new Error('outcome_unknown');
  }
  return run;
}
