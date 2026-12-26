'use client';

import { useEffect } from 'react';
import { useAuth } from '@/contexts/AccountProvider';
import { batchGetETLTaskStatus } from '@/client/application/imports/tasks';
import { usePendingTasks, useTaskActions } from '@/contexts/TaskProvider';
import { isPollable } from '@/lib/tasks/model';

/** The single backend task poller: immediately, then every three seconds while
 * real file tasks are pending/processing. Upload/finalize remain client-owned. */
export function BackgroundTaskNotifier() {
  const { userId } = useAuth();
  const tasks = usePendingTasks();
  const actions = useTaskActions();
  const pollKey = JSON.stringify(tasks.filter(isPollable).map(task => [task.projectId, task.taskId]));

  useEffect(() => {
    if (!userId || pollKey === '[]') return;
    let disposed = false;
    let checking = false;
    const check = async () => {
      if (checking) return;
      const ids = actions.snapshot().filter(isPollable).map(task => task.taskId);
      if (!ids.length) return;
      checking = true;
      try {
        const response = await batchGetETLTaskStatus(ids);
        if (!disposed) actions.applyPoll(response.tasks);
      } catch (error) {
        console.error('Failed to check ETL task status:', error);
      } finally {
        checking = false;
      }
    };
    void check();
    const timer = setInterval(check, 3000);
    return () => { disposed = true; clearInterval(timer); };
  }, [actions, pollKey, userId]);

  const hasInFlight = tasks.some(task => task.status === 'uploading' || task.status === 'finalizing');
  useEffect(() => {
    if (!hasInFlight) return;
    const warn = (event: BeforeUnloadEvent) => { event.preventDefault(); event.returnValue = ''; };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [hasInFlight]);

  useEffect(() => {
    actions.sweep();
    const timer = setInterval(actions.sweep, 60_000);
    return () => clearInterval(timer);
  }, [actions]);

  useEffect(() => {
    const debugWindow = window as Window & { clearETLTasks?: () => void };
    debugWindow.clearETLTasks = actions.clearAllTasks;
    return () => { delete debugWindow.clearETLTasks; };
  }, [actions]);
  return null;
}
