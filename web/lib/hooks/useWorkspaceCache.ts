import { useMemo } from 'react';
import { useSWRConfig, type ScopedMutator } from 'swr';
import { normalizeTreePath } from '@/client/application/repository/published';
import { workspaceKeys } from '@/lib/queryKeys';

// Capture the originating provider, including for delayed folder confirmations.
// Never mutate another login's SWR cache through the global singleton.
export function workspaceCache(mutate: ScopedMutator) {
  return {
    refreshAllContentNodes(project: string) {
      return mutate(key => Array.isArray(key) && key[0] === 'tree' && key[1] === project);
    },
    refreshFolderNodes(project: string, ...paths: (string | null | undefined)[]) {
      const unique = new Set(paths.map(normalizeTreePath));
      return mutate(key => Array.isArray(key) && key[0] === 'tree' && key[1] === project && unique.has(key[2]));
    },
    refreshProjectHistory(project: string) {
      return mutate(key => Array.isArray(key) && key[0] === 'project-history' && key[1] === project);
    },
    refreshToolsByPath(path?: string, project = '') {
      if (project) return mutate(['tools-by-project', project]);
      return path ? mutate(workspaceKeys.tools('', path)) : Promise.resolve(undefined);
    },
  };
}

export function useWorkspaceCache() {
  const { mutate } = useSWRConfig();
  return useMemo(() => workspaceCache(mutate), [mutate]);
}
