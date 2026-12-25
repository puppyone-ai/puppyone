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
