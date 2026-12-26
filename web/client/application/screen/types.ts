import type { ComputeState, WorkbenchSandboxInfo } from '../cloudComputers/types';
import type { ComputerSettings } from '../cloudComputers/workbench';

export type StreamPhase = 'idle' | 'connecting' | 'connected' | 'asleep' | 'failed';

export type PoolSlice = {
  agentCompute?: Record<string, ComputeState>;
  sandbox: Record<string, WorkbenchSandboxInfo | null>;
};

/** Application needs machine status and explicit admission actions. It never
 * imports or owns the React store, its views, or their selection state. */
export interface ScreenComputers {
  getSnapshot(): PoolSlice;
  peekWorkbench(project: string): Promise<string | null>;
  peekAgentCompute(project: string, signal: AbortSignal): Promise<unknown>;
  wakeForScreen(project: string): Promise<string | null>;
  checkScreenAccess(project: string): Promise<boolean | undefined>;
  updateSandboxSettings(project: string, patch: ComputerSettings): Promise<WorkbenchSandboxInfo>;
}
