import useSWR, { useSWRConfig } from 'swr';
import { useMemo } from 'react';
import { useAuth } from '@/contexts/AccountProvider';
import {
  bindDirectory, includeProject, projectListKey, RejectedDirectory,
} from '@/client/application/projects/directory';
import type { ProjectInfo } from '@/client/application/projects/catalog';

// All directory subscriptions recover independently. The provider owns lifetime
// and deduplication. SWR backs off with jitter and pauses while hidden/offline.
export function useDirectory<T>(key: readonly string[] | null, read: () => Promise<T>) {
  const query = useSWR(key, bindDirectory(read), {
    keepPreviousData: false,
    revalidateOnFocus: true,
    revalidateOnReconnect: true,
    focusThrottleInterval: 10_000,
    dedupingInterval: 5_000,
    errorRetryInterval: 2_000,
    errorRetryCount: undefined,
  });
  const value = key ? query.data : undefined;
  const rejected = value instanceof RejectedDirectory;
  return {
    data: rejected ? undefined : value,
    error: rejected ? value.error : query.error,
    isLoading: query.isLoading,
    mutate: query.mutate,
  };
}

export function useProjectMutations() {
  const { userId } = useAuth();
  const { mutate } = useSWRConfig();
  return useMemo(() => ({
    async refreshProjects(org: string | null | undefined) {
      const key = projectListKey(org, userId);
      if (!key) return;
      void mutate('orphan-tables').catch(() => {});
      return mutate(key);
    },
    async upsertProjectCache(org: string, project: ProjectInfo) {
      const key = projectListKey(org, userId);
      if (!key || project.org_id !== org) return;
      return mutate<ProjectInfo[] | RejectedDirectory>(
        key, current => includeProject(current, org, project), { revalidate: false },
      );
    },
  }), [mutate, userId]);
}
