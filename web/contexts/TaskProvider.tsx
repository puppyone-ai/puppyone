'use client';

import { createContext, useContext, useEffect, useMemo, useRef, type ReactNode } from 'react';
import useSWR, { useSWRConfig } from 'swr';
import { AccountQueries } from './AccountQueries';
import { useAuth } from '@/contexts/AccountProvider';
import { createTaskActions } from '@/lib/tasks/actions';
import { EMPTY_PROGRESS, EMPTY_TASKS, readStoredTasks, taskStorageKey, type PendingTask } from '@/lib/tasks/model';

import { etlTaskKeys } from '@/lib/queryKeys';

const TaskContext = createContext<ReturnType<typeof createTaskActions> | null>(null);

// Task actions and their consumers must always use the very same provider.
// Keep cleanup outside the keyed subtree so it observes both login identities.
export function TaskProvider({ children }: { children: ReactNode }) {
  const { userId } = useAuth();
  const previous = useRef(userId);
  useEffect(() => {
    const old = previous.current;
    previous.current = userId;
    try {
      sessionStorage.removeItem('etl_pending_tasks');
      if (old && old !== userId) sessionStorage.removeItem(taskStorageKey(old));
    } catch { /* Storage may be disabled. */ }
  }, [userId]);
  return <AccountQueries owner={userId}>
    <TaskSession>{children}</TaskSession>
  </AccountQueries>;
}

/** Only command lifetime belongs here; task data is owned by the SWR provider. */
function TaskSession({ children }: { children: ReactNode }) {
  const { userId } = useAuth();
  const { cache, mutate } = useSWRConfig();
  const generation = useMemo(() => ({ userId }), [userId]);
  const identity = useRef(generation);
  identity.current = generation;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const actions = useMemo(() => createTaskActions({
    accountId: userId ?? '', cache, mutate,
    isActive: () => Boolean(userId) && identity.current === generation && mounted.current,
  }), [cache, generation, mutate, userId]);
  return <TaskContext.Provider value={actions}>{children}</TaskContext.Provider>;
}

export function useHasTaskProvider(): boolean {
  return useContext(TaskContext) !== null;
}

export function useTaskActions(projectId?: string | null, orgId?: string) {
  const actions = useContext(TaskContext);
  if (!actions) throw new Error('Task actions require TaskProvider');
  return useMemo(() => ({
    ...actions,
    addPendingTasks: (tasks: Omit<PendingTask, 'timestamp'>[]) => actions.addPendingTasks(tasks.map(task => ({ ...task, orgId: task.orgId ?? orgId }))),
    updateTaskStatusById: (taskId: string, status: PendingTask['status'], patch?: Partial<Pick<PendingTask, 'progress' | 'error'>>) => {
      if (projectId) actions.updateTaskStatusById(projectId, taskId, status, patch);
    },
    replaceTaskId: (oldId: string, newId: string) => { if (projectId) actions.replaceTaskId(projectId, oldId, newId); },
    updateTaskProgress: (taskId: string, progress: number) => { if (projectId) actions.updateTaskProgress(projectId, taskId, progress); },
  }), [actions, orgId, projectId]);
}

const localQueryConfig = { revalidateOnFocus: false, revalidateOnReconnect: false };

export function usePendingTasks(projectId?: string | null) {
  const { userId } = useAuth();
  const { data } = useSWR(userId ? etlTaskKeys.list(userId) : null,
    () => readStoredTasks(userId!), localQueryConfig);
  const tasks = userId ? data ?? EMPTY_TASKS : EMPTY_TASKS;
  return useMemo(() => projectId === undefined ? tasks : tasks.filter(task => task.projectId === projectId), [projectId, tasks]);
}

export function useTaskProgress() {
  const { userId } = useAuth();
  const { data } = useSWR<Record<string, number>>(userId ? etlTaskKeys.progress(userId) : null, null, localQueryConfig);
  return userId ? data ?? EMPTY_PROGRESS : EMPTY_PROGRESS;
}
