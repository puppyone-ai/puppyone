'use client';

import { createContext, useCallback, useContext, useSyncExternalStore } from 'react';
import {
  getWorkspacePreferences, setWorkspaceViewMode, subscribePreferences, DEFAULT_WORKSPACE_PREFERENCES,
  type WorkspaceViewMode, type WorkspacePreferences,
} from '@/client/application/preferences';
export * from '@/client/application/preferences';

/** Changing the shell can unmount the editor without changing its route. */
export const WorkspaceViewGuard = createContext<((target: string) => boolean) | null>(null);

export function useSelectWorkspaceView() {
  const confirmLeave = useContext(WorkspaceViewGuard);
  return useCallback((view: WorkspaceViewMode) => {
    if (getWorkspacePreferences().workspaceView === view) return;
    if (confirmLeave && !confirmLeave(window.location.pathname + window.location.search)) return;
    setWorkspaceViewMode(view);
  }, [confirmLeave]);
}

export function useWorkspacePreferences(): WorkspacePreferences {
  return useSyncExternalStore(
    subscribePreferences,
    getWorkspacePreferences,
    () => DEFAULT_WORKSPACE_PREFERENCES,
  );
}
