import type { PersonalSession } from './session';
import type { Chat, Project, Directory, Page, Run, Turn } from '../../bindings/personalTypes';
export type { Chat, Directory, Page, Provider, ProviderModel, Run, RunEvent } from '../../bindings/personalTypes';

export async function readDirectory(client: PersonalSession): Promise<Directory> {
  let revision = '';
  let projects: Project[] = [];
  const sessions: Chat[] = [];
  for (;;) {
    const offset = sessions.length;
    let page: Page;
    try {
      page = await client.page(revision, offset);
    } catch (error) {
      if (offset || !(error instanceof Error) || error.message !== 'unsupported') throw error;
      const legacy = await client.legacyChats();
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

export async function submit(client: PersonalSession, turn: Turn) {
  // Only look up the receipt after an ambiguous failure. Never re-send the turn.
  const reply = await client.submit(turn).catch(async error => {
    if (!['timeout', 'outcome_unknown'].includes(error.message)) throw error;
    return client.receipt(turn.requestId, turn.sessionId);
  });
  const run = reply.run;
  if (!run?.sessionId || run.requestId !== turn.requestId || (turn.sessionId && run.sessionId !== turn.sessionId)) {
    throw new Error('outcome_unknown');
  }
  return run;
}
