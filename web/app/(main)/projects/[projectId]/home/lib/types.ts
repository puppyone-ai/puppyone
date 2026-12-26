import type { TreeEntry } from '@/client/application/repository/published';
import type { DashboardResource } from '@/client/application/projects/resources';

export type { ResourceDashboard as ProjectDashboard } from '@/client/application/projects/resources';
export { dashboardResourceKey } from '@/client/application/projects/resources';
export type ApDirection = 'inbound' | 'outbound' | 'bidirectional';

/** Display enrichment only. Resource kind/ID/target remain authoritative. */
export type DashboardEntrypoint = DashboardResource & { displayProvider: string };
export function dashboardEntrypoint(resource: DashboardResource): DashboardEntrypoint {
  return { ...resource, displayProvider: resource.resource_kind === 'access' ? resource.kind : resource.provider };
}

export interface TreeNode {
  entry: TreeEntry;
  children: TreeNode[];
}
