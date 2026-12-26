import { loadedClient } from './runtime';
import type { Turn } from '../application/personal/session';

type AgentIntent =
  | { kind: 'inspectAgent'; runtime?: string; refresh: boolean }
  | { kind: 'readDirectory'; revision: string; offset: number }
  | { kind: 'listLegacySessions' }
  | { kind: 'readHistory'; session: string }
  | { kind: 'submit'; turn: Turn }
  | { kind: 'receipt'; session?: string; request: string }
  | { kind: 'poll' | 'watch'; session: string; run: string; after: number }
  | { kind: 'unwatch'; session?: string; subscription: string }
  | { kind: 'stop'; session: string; run: string }
  | { kind: 'decide'; session: string; run: string; call: string; decision: string; allow: boolean };
type FileIntent = { kind: 'listFiles' | 'readFile'; path: string };

function prepare(intent: AgentIntent | FileIntent) {
  const client = loadedClient();
  if (!client) throw new Error('client_unavailable');
  return JSON.parse(client.personal_action(JSON.stringify(intent))) as
    | { channel: 'agent'; request: object; workspace?: string }
    | { channel: 'files'; request: object };
}

export function agentMessage(intent: AgentIntent) {
  const message = prepare(intent);
  if (message.channel !== 'agent') throw new Error('invalid_intent');
  return message;
}

export function fileMessage(intent: FileIntent) {
  const message = prepare(intent);
  if (message.channel !== 'files') throw new Error('invalid_intent');
  return message;
}
