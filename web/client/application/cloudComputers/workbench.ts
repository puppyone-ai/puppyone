import { raw } from '../../cloud_access/api';
import type { LiveWorkspace } from '@/client/application/files/live';
import type { WorkbenchSandboxInfo, WorkbenchMemberPresence } from './types';
import type { PersonalAgentOperation } from '@/client/application/cloudComputers/cli';

export interface WorkbenchStatusPayload {
  workspace?: (LiveWorkspace & {
    operation?: PersonalAgentOperation | null;
    sandbox?: WorkbenchSandboxInfo | null;
  }) | null;
  sandbox?: WorkbenchSandboxInfo | null;
}

export interface PresencePayload {
  members?: WorkbenchMemberPresence[];
  activity_buckets?: number[];
  active_runs?: number;
}

export interface ComputerSettings {
  desktop?: boolean;
  screen_stream?: boolean;
  isolated_agent_sandboxes?: boolean;
  apply_now?: boolean;
}

/** Passive status reads never start a billable machine. Only an explicit
 * application action may pass 'open'. Long polling is a read of that state. */
export const cloudWorkbench = {
  status(project: string, step: 'open' | 'poll' | 'status' = 'status', signal?: AbortSignal) {
    const action = step === 'open' ? 'computers.open' : 'computers.status';
    return raw<WorkbenchStatusPayload>([action, project], { signal }, step === 'poll' ? 'wait_seconds=10' : '');
  },
  configure(project: string, settings: ComputerSettings) {
    return raw<WorkbenchSandboxInfo>(['computers.configure', project], {
      body: JSON.stringify(settings), timeoutMs: settings.apply_now ? 90_000 : undefined,
    });
  },
  presence(project: string, activePath: string | null, leaving: boolean) {
    return raw<PresencePayload>(['computers.presence', project], {
      body: JSON.stringify({ active_path: activePath, leaving }), keepalive: leaving,
    });
  },
};
