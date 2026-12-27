'use client';

import { useProjectTools, useTreeDir } from '@/lib/hooks/useData';
import { listMcpEndpoints } from '@/client/application/access/mcpEndpoints';
import { getRepoIdentity, listAccessSurfaces, listScopes } from '@/client/application/access/repository';
import useSWR from 'swr';

const decorationConfig = { revalidateOnFocus: false, dedupingInterval: 60000, keepPreviousData: false };

/** Foreground: only this project's root. Background: file badges / connection
 * metadata after that snapshot exists. No arbitrary delay and no all-project
 * tree traversal. Expanded directories share useTreeDir's per-path cache. */
export function useFileWorkspaceQueries(projectId: string) {
  const root = useTreeDir(projectId, '');
  const enabled = Boolean(projectId) && root.hasLoaded;
  // Warm the project-wide index shared by useToolsByPath.
  useProjectTools(enabled ? projectId : undefined);
  const mcp = useSWR(enabled ? ['mcp-endpoints', projectId] : null,
    () => listMcpEndpoints(projectId), decorationConfig);
  const scopes = useSWR(enabled ? ['repo-scopes', projectId] : null,
    () => listScopes(projectId), decorationConfig);
  const connectors = useSWR(enabled ? ['repo-connectors', projectId] : null,
    () => listAccessSurfaces(projectId), decorationConfig);
  const identity = useSWR(enabled ? ['repo-identity', projectId] : null,
    () => getRepoIdentity(projectId), decorationConfig);
  return { root, mcp, scopes, connectors, identity };
}
