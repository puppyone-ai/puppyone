import type { DeploymentSnapshot } from '@/lib/deployment';
import { loadClient, loadedClient } from '../bindings/runtime';
import { publicData } from '../cloud_access/api';

export type DirectoryState = 'loading' | 'unavailable' | 'disabled' | 'ready' | 'stale';

// The browser sends neither credentials nor an API origin. Next projects
// the configured upstream. Rust validates the projection and any transition.
export async function refreshDeployment(previous?: DeploymentSnapshot | null): Promise<DeploymentSnapshot> {
  const client = await loadClient();
  let raw = '';
  let status = 200;
  try {
    raw = JSON.stringify(await publicData(['deployment.read']));
  } catch (error) {
    const code = (error as { status?: number } | null)?.status;
    if (!code) throw error;
    status = code;
  }
  const projection = client.read_deployment_snapshot(previous ? JSON.stringify(previous) : '', status, raw);
  if (!projection) throw new Error('Deployment configuration unavailable');
  return JSON.parse(projection);
}

// No policy is synthesized while the module itself is unavailable. The
// cache's ordinary retry interval governs the module-load retry.
export function deploymentRetryDelay(attempt: number) {
  return loadedClient()?.deployment_retry_after_ms(attempt);
}

export function directoryState(snapshot: DeploymentSnapshot | undefined, failed: boolean): DirectoryState {
  if (!snapshot) return failed ? 'unavailable' : 'loading';
  if (snapshot.source === 'denied') return 'unavailable';
  if (failed) return 'stale';
  return snapshot.directories === 'disabled' ? 'disabled' : 'ready';
}

// Bind the Rust projection to one authenticated account. Never subscribe
// using an organization ID, a previous login or an inbound sharing setting.
export function directoryOwners(sources: DeploymentSnapshot['directories'] | undefined, owner: string | null) {
  return {
    personal: sources === 'both' || sources === 'personal' ? owner : null,
    cloud: sources === 'both' || sources === 'cloud' ? owner : null,
  };
}
