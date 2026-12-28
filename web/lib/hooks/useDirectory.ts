import useSWR, { useSWRConfig } from 'swr';
import { useCallback, useMemo } from 'react';
import { useQueryOwner } from './queryOwner';
import {
  bindDirectory, includeProject, obsoleteDirectoryKey, projectListKey, RejectedDirectory,
} from '@/client/application/projects/directory';
import type { ProjectInfo } from '@/client/application/projects/catalog';

// All directory subscriptions recover independently. The provider owns lifetime
// and deduplication. SWR backs off with jitter and pauses while hidden/offline.
export function useDirectory<T>(key: readonly string[] | null, read: () => Promise<T>) {
  const query = useSWR(key, bindDirectory(read), {
    keepPreviousData: false,
    revalidateOnFocus: true,
    revalidateOnReconnect: true,
    // Share the in-flight read, but never satisfy a reconnect with a completed
    // response from before the outage. Focus events have their own throttle.
    dedupingInterval: 0,
    focusThrottleInterval: 10_000,
    errorRetryInterval: 2_000,
    errorRetryCount: undefined,
  });
  const value = key ? query.data : undefined;
  const rejected = value instanceof RejectedDirectory;
  return {
    data: rejected ? undefined : value,
    error: rejected ? value.error ?? query.error : query.error,
    rejected,
    isLoading: query.isLoading,
    mutate: query.mutate,
  };
}

// Atomically replace cached decisions and fence pending reads. The marker
// also rejects a late optimistic creation until the next successful list.
export function useWithdrawDirectories() {
  const { mutate } = useSWRConfig();
  return useCallback((owner: string, memberships?: ReadonlySet<string>) => {
    void mutate(key => obsoleteDirectoryKey(key, owner, memberships),
      new RejectedDirectory(), { revalidate: false }).catch(() => {});
  }, [mutate]);
}

export function useProjectMutations() {
  const userId = useQueryOwner();
  const { mutate } = useSWRConfig();
  return useMemo(() => ({
    async refreshProjects(org: string | null | undefined) {
      const key = projectListKey(org, userId);
      if (!key) return;
      void mutate('orphan-tables').catch(() => {});
      return mutate(key);
    },
    async removeProjectCache(org: string, projectId: string) {
      const key = projectListKey(org, userId);
      if (!key) return;
      return mutate<ProjectInfo[] | RejectedDirectory>(
        key, current => Array.isArray(current)
          ? current.filter(row => row.id !== projectId || row.org_id !== org)
          : current,
      );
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
