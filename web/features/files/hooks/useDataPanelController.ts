'use client';


import {
  useCallback,
  useMemo,
  useState,
  type Dispatch,
  type SetStateAction,
} from 'react';

import { getApiBase } from '@/features/files/components/access-points/labels';
import type { EditorTarget } from '@/features/files/components/right-panel';
import { selectFilePanel, useProjectSession, useProjectSessionApi } from '@/contexts/workspace/session';
import { canonicalProjectGitUrl } from '@/client/application/repository/gitRemote';
import {
  matchRepositoryViewForPath,
  repositoryViewKey,
  type AccessSurface,
  type RepositoryView,
} from '@/client/application/access/repository';

function normalizeAccessPath(path: string | null | undefined): string {
  return (path ?? '').trim().replace(/^\/+|\/+$/g, '').replace(/\/+/g, '/');
}

export function useDataPanelController({
  projectId,
  effectiveNodeId,
  scopes,
  connectorsByTarget,
  mutateRepo,
  refreshAgents,
  setEditorTarget,
  setIsEditorFullScreen,
}: {
  projectId: string;
  effectiveNodeId: string;
  scopes: RepositoryView[];
  connectorsByTarget: Map<string, AccessSurface[]>;
  mutateRepo: () => Promise<unknown>;
  refreshAgents: () => Promise<unknown> | unknown;
  setEditorTarget: Dispatch<SetStateAction<EditorTarget | null>>;
  setIsEditorFullScreen: Dispatch<SetStateAction<boolean>>;
}) {
  const session = useProjectSessionApi();
  const panelState = useProjectSession(selectFilePanel);
  const openPanel = useProjectSession(state => state.openPanel);
  const closePanel = useProjectSession(state => state.closePanel);
  const [accessOverviewOpen, setAccessOverviewOpen] = useState(false);
  const [quickAccessTargetKey, setQuickAccessTargetKey] = useState<string | null>(null);
  const [quickAccessScopeFallback, setQuickAccessScopeFallback] = useState<RepositoryView | null>(null);
  const [createAccessInitialPath, setCreateAccessInitialPath] = useState<string | null>(null);
  const rootScope = useMemo(() => matchRepositoryViewForPath('', scopes), [scopes]);
  const rootGitRemoteUrl = useMemo(() => {
    if (!rootScope) return null;
    return canonicalProjectGitUrl(getApiBase(), projectId);
  }, [projectId, rootScope]);

  const quickAccessScope = useMemo(() => {
    if (!quickAccessTargetKey) return null;
    return scopes.find((scope) => repositoryViewKey(scope) === quickAccessTargetKey)
      ?? quickAccessScopeFallback;
  }, [quickAccessScopeFallback, quickAccessTargetKey, scopes]);
  const quickAccessConnectors = useMemo(
    () => quickAccessScope ? connectorsByTarget.get(repositoryViewKey(quickAccessScope)) ?? [] : [],
    [connectorsByTarget, quickAccessScope],
  );

  const refreshRepoAndAgents = useCallback(async () => {
    await mutateRepo();
    await refreshAgents();
  }, [mutateRepo, refreshAgents]);

  const closeRightPanel = useCallback(() => {
    setEditorTarget(null);
    setIsEditorFullScreen(false);
    closePanel();
  }, [closePanel, setEditorTarget, setIsEditorFullScreen]);

  const openVersionHistoryPanel = useCallback(() => {
    if (!effectiveNodeId) return;
    setEditorTarget(null);
    setIsEditorFullScreen(false);
    openPanel({ type: 'version_history', nodeId: effectiveNodeId });
  }, [effectiveNodeId, openPanel, setEditorTarget, setIsEditorFullScreen]);

  const openCreateAccessModal = useCallback((folderPath: string | null | undefined) => {
    setEditorTarget(null);
    setIsEditorFullScreen(false);
    setAccessOverviewOpen(false);
    setQuickAccessTargetKey(null);
    setQuickAccessScopeFallback(null);
    setCreateAccessInitialPath(normalizeAccessPath(folderPath));
  }, [setEditorTarget, setIsEditorFullScreen]);

  const openQuickAccessModal = useCallback((scope: RepositoryView) => {
    setEditorTarget(null);
    setIsEditorFullScreen(false);
    setAccessOverviewOpen(false);
    setCreateAccessInitialPath(null);
    setQuickAccessScopeFallback(scope);
    setQuickAccessTargetKey(repositoryViewKey(scope));
  }, [setEditorTarget, setIsEditorFullScreen]);

  const openAccessOverviewModal = useCallback(() => {
    setEditorTarget(null);
    setIsEditorFullScreen(false);
    setQuickAccessTargetKey(null);
    setQuickAccessScopeFallback(null);
    setCreateAccessInitialPath(null);
    setAccessOverviewOpen(true);
    if (session.getState().panel.type === 'access_list') closePanel();
  }, [closePanel, session, setEditorTarget, setIsEditorFullScreen]);

  const openRootGitRemotePanel = useCallback(() => {
    setEditorTarget(null);
    setIsEditorFullScreen(false);

    if (rootScope) {
      openQuickAccessModal(rootScope);
    } else {
      openCreateAccessModal(null);
    }
  }, [
    openCreateAccessModal,
    openQuickAccessModal,
    rootScope,
    setEditorTarget,
    setIsEditorFullScreen,
  ]);

  const openShareWithAI = useCallback((folderPath: string | null | undefined) => {
    const normalizedPath = normalizeAccessPath(folderPath);
    const existingScope = matchRepositoryViewForPath(normalizedPath, scopes);
    if (existingScope) {
      setEditorTarget(null);
      setIsEditorFullScreen(false);
      openPanel({
        type: 'access_list',
        view: 'detail',
        selectedTargetKey: repositoryViewKey(existingScope),
      });
      return;
    }
    openCreateAccessModal(normalizedPath);
  }, [openCreateAccessModal, openPanel, scopes, setEditorTarget, setIsEditorFullScreen]);

  const closeAccessOverviewModal = useCallback(() => {
    setAccessOverviewOpen(false);
  }, []);

  const closeQuickAccessModal = useCallback(() => {
    setQuickAccessTargetKey(null);
    setQuickAccessScopeFallback(null);
  }, []);

  const closeCreateAccessModal = useCallback(() => {
    setCreateAccessInitialPath(null);
  }, []);

  const handleDataAccessCreated = useCallback(async (scope: RepositoryView) => {
    try {
      await refreshRepoAndAgents();
    } finally {
      setQuickAccessScopeFallback(scope);
      setQuickAccessTargetKey(repositoryViewKey(scope));
    }
  }, [refreshRepoAndAgents]);

  const openAccessFullSettings = useCallback((targetKey: string) => {
    closeQuickAccessModal();
    openPanel({ type: 'access_list', view: 'settings', selectedTargetKey: targetKey });
  }, [closeQuickAccessModal, openPanel]);

  return {
    panelState,
    openPanel,
    closePanel,
    rootGitRemoteUrl,
    accessOverviewOpen,
    quickAccessScope,
    quickAccessConnectors,
    createAccessInitialPath,
    closeRightPanel,
    openVersionHistoryPanel,
    openRootGitRemotePanel,
    openShareWithAI,
    openAccessOverviewModal,
    openQuickAccessModal,
    openCreateAccessModal,
    closeAccessOverviewModal,
    closeQuickAccessModal,
    closeCreateAccessModal,
    handleDataAccessCreated,
    openAccessFullSettings,
  };
}
