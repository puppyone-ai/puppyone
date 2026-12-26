import type { CloudTransport } from "../transport";

export interface SandboxMountPermissions {
  read: boolean;
  write: boolean;
  exec: boolean;
}

export interface SandboxMount {
  path: string;
  mount_path: string;
  permissions: SandboxMountPermissions;
}

export interface SandboxResourceLimits {
  memory_mb: number;
  cpu_shares: number;
}

export type SandboxRuntime = "alpine" | "python" | "node";

export interface SandboxEndpoint {
  id: string;
  project_id: string;
  path: string | null;
  name: string;
  description: string | null;
  access_key: string;
  mounts: SandboxMount[];
  runtime: SandboxRuntime;
  timeout_seconds: number;
  resource_limits: SandboxResourceLimits;
  status: string;
  created_at: string;
  updated_at: string;
}

export interface CreateSandboxEndpointParams {
  project_id: string;
  name?: string;
  path?: string;
  description?: string;
  mounts?: { path: string; mount_path?: string; permissions?: Partial<SandboxMountPermissions> }[];
  runtime?: SandboxRuntime;
  timeout_seconds?: number;
  resource_limits?: Partial<SandboxResourceLimits>;
}

export type UpdateSandboxEndpointParams = Partial<{
  name: string;
  description: string;
  path: string;
  status: string;
  mounts: { path: string; mount_path?: string; permissions?: Partial<SandboxMountPermissions> }[];
  runtime: SandboxRuntime;
  timeout_seconds: number;
  resource_limits: Partial<SandboxResourceLimits>;
}>;

/** Bind the sandbox-endpoint API to a platform transport (ISSUE-022). */
export function createSandboxEndpointsApi(t: CloudTransport) {
  return {
    listSandboxEndpoints(projectId: string): Promise<SandboxEndpoint[]> {
      return t.request<SandboxEndpoint[]>(['sandbox.list'], { query: `project_id=${encodeURIComponent(projectId)}` });
    },
    getSandboxEndpoint(id: string): Promise<SandboxEndpoint> {
      return t.request<SandboxEndpoint>(['sandbox.read', id]);
    },
    async getSandboxEndpointByPath(path: string): Promise<SandboxEndpoint | null> {
      try {
        return await t.request<SandboxEndpoint>(['sandbox.byPath', path]);
      } catch {
        return null;
      }
    },
    createSandboxEndpoint(params: CreateSandboxEndpointParams): Promise<SandboxEndpoint> {
      return t.request<SandboxEndpoint>(['sandbox.create'], { body: params });
    },
    updateSandboxEndpoint(id: string, params: UpdateSandboxEndpointParams): Promise<SandboxEndpoint> {
      return t.request<SandboxEndpoint>(['sandbox.update', id], { body: params });
    },
    async deleteSandboxEndpoint(id: string): Promise<void> {
      await t.request(['sandbox.remove', id]);
    },
    regenerateSandboxEndpointKey(id: string): Promise<SandboxEndpoint> {
      return t.request<SandboxEndpoint>(['sandbox.regenerate', id], { body: {} });
    },
  };
}
