export type ComputeState =
  | { status: 'cold' }
  | { status: 'connecting'; generation: number; detail: string }
  | { status: 'live'; workbenchId: string; generation: string }
  | { status: 'failed'; message: string; code?: string; retryable?: boolean };

export interface SandboxFeatureInfo {
  id: string;
  surface?: string | null;
  transport?: string | null;
  installed: boolean;
  enabled: boolean;
  reason?: string | null;
  preview?: boolean;
}

export interface WorkbenchSandboxInfo {
  profile?: string | null;
  next_profile?: string | null;
  desktop_entitled?: boolean;
  settings?: Record<string, boolean>;
  features: SandboxFeatureInfo[];
}

export interface WorkbenchMemberPresence {
  user_id: string;
  display_name?: string | null;
  email?: string | null;
  avatar_url?: string | null;
  here: boolean;
  working: boolean;
  active_agent?: string | null;
  doing?: string | null;
  active_path?: string | null;
  last_seen_at?: string | null;
}
