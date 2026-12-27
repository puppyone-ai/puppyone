import type { DeploymentSnapshot } from '@/lib/deployment';
import { loadClient } from '../bindings/runtime';
import { publicData } from '../cloud_access/api';

export type DirectoryState = 'loading' | 'unavailable' | 'disabled' | 'ready' | 'stale';

export async function refreshDeployment(published = false): Promise<DeploymentSnapshot> {
  const document = await publicData(['deployment.read']);
  const client = await loadClient();
  const projection = client.read_deployment_snapshot(JSON.stringify(document));
  if (!projection) throw new Error('Deployment configuration unavailable');
  const next: DeploymentSnapshot = JSON.parse(projection);
  // A later 404 must not undo explicit restrictions already received by this client.
  if (published && next.source === 'legacy') throw new Error('Deployment configuration missing');
  return next;
}

export function directoryState(snapshot: DeploymentSnapshot | undefined, failed: boolean): DirectoryState {
  if (!snapshot) return failed ? 'unavailable' : 'loading';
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
