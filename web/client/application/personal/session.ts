import { loadClient, loadedClient } from '../../bindings/runtime';
import { agentMessage, fileMessage } from '../../bindings/personal';
import { currentLogin } from '../login';
import { openServerRelay } from './admission';
import { type Caller, enroll, knownCaller, certificate } from '../../cloud_access/computerIdentity';
import { connectServer, type ServerChannel } from '../../server_access/personal/connection';
import type { Chat, Page, Provider, Run, RunEvent } from './directory';

export { enroll, knownCaller, type Caller };
type Entry = { name: string; size: number; kind: 'file' | 'directory'; modified_ns?: string };
type Listing = { entries: Entry[]; incomplete?: boolean };
export type Catalog = {
  providers: Provider[];
  agentList?: { id: string; availability: string }[];
  runtimeReadiness?: { status: string; code: string };
};
export type Turn = {
  sessionId?: string; requestId: string; providerId?: string; modelId?: string; effort?: string; modeId?: string;
  parts: ({ type: 'text'; text: string } | {
    type: 'attachment'; kind: 'image'; name: string; mimeType: string; dataBase64: string;
  })[];
};

/** A session can only be used through the actions supported by the portable
 * application. Protocol messages and connection details never reach React. */
export class PersonalSession {
  readonly subscribe: ServerChannel['subscribe'];

  constructor(private readonly port: ServerChannel) {
    this.subscribe = port.subscribe;
  }

  private async agent<T>(intent: Parameters<typeof agentMessage>[0]) {
    const { request, workspace } = agentMessage(intent);
    if (workspace) return this.port.chat<T>(request, workspace);
    return this.port.chat<T>(request);
  }

  async inspect(runtime: string, refresh: boolean) {
    const { capabilities } = await this.agent<{ capabilities: Catalog }>({
      kind: 'inspectAgent', runtime: runtime || undefined, refresh,
    });
    if (!Array.isArray(capabilities?.providers)) throw new Error('invalid_catalog');
    return capabilities;
  }

  page(revision: string, offset: number) {
    return this.agent<Page>({ kind: 'readDirectory', revision, offset });
  }

  legacyChats() {
    return this.agent<{ sessions: Chat[] }>({ kind: 'listLegacySessions' });
  }

  history(session: string) {
    return this.agent<{ runs: Run[] }>({ kind: 'readHistory', session });
  }

  submit(turn: Turn) {
    return this.agent<{ run: Run }>({ kind: 'submit', turn });
  }

  receipt(request: string, session?: string) {
    return this.agent<{ run: Run | null }>({ kind: 'receipt', request, session });
  }

  poll({ id, sessionId, sequence }: Run) {
    return this.agent<{ events: RunEvent[] }>({ kind: 'poll', session: sessionId, run: id, after: sequence ?? 0 });
  }

  stop(session: string, run: string) {
    return this.agent({ kind: 'stop', session, run });
  }

  decide(session: string, run: string, call: string, allow: boolean) {
    return this.agent({ kind: 'decide', session, run, call, allow, decision: crypto.randomUUID() });
  }

  async listFiles(path: string) {
    return this.port.files<Listing>(fileMessage({ kind: 'listFiles', path }).request);
  }

  async readPreview(path: string, limit: number) {
    const { request } = fileMessage({ kind: 'readFile', path });
    const result = await this.port.files<{ content_base64: string }>(request);
    const raw = atob(result.content_base64);
    if (raw.length > limit || raw.includes('\0')) throw new Error('invalid_preview');
    return new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(raw, ch => ch.charCodeAt(0)));
  }
}

export async function openFolderSession(
  caller: Caller, registration: string, folder: string, controller: AbortController,
) {
  const login = currentLogin();
  login.addEventListener('abort', () => controller.abort(), { once: true, signal: controller.signal });
  if (!loadedClient()) await loadClient();
  controller.signal.throwIfAborted();
  const session = await connectServer({
    issue: key => certificate(caller, registration, key, controller.signal),
    open: () => openServerRelay(caller, 'tunnel', folder, controller.signal),
  }, folder, controller);
  controller.signal.throwIfAborted();
  return new PersonalSession(session);
}
