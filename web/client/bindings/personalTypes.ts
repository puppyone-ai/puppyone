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

export interface Chat { id: string; title?: string; projectId?: string; providerId?: string; updatedAt?: string; archived?: boolean; historyOnly?: boolean }
export interface Project { id: string; name: string; kind?: 'chats' | 'workspace' | 'custom' }
export interface Directory { sessions: Chat[]; projects: Project[] }
export interface Page { next: number; directory: Directory & { revision: string } }
export interface ProviderModel {
  id: string; displayName?: string; isDefault?: boolean;
  reasoningEfforts?: string[]; defaultReasoningEffort?: string;
}
export interface Provider {
  id: string; iconKey?: string; displayName: string; models?: string[];
  modelInfos?: ProviderModel[]; modes?: string[];
}

export type Turn = {
  sessionId?: string; requestId: string; providerId?: string; modelId?: string; effort?: string; modeId?: string;
  parts: ({ type: 'text'; text: string } | {
    type: 'attachment'; kind: 'image'; name: string; mimeType: string; dataBase64: string;
  })[];
};
