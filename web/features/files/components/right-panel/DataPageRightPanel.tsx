'use client';

import { usePublishActiveFile } from '@/contexts/workspace/activeFile';

import { DocumentEditor } from '@/components/RightAuxiliaryPanel/DocumentEditor';
import { PageLoading } from '@/components/loading';
import { WorkspaceInspectorRegion } from '@/components/sidebar/WorkspaceInspectorRegion';
import { useEditorSaveGuards } from '@/features/files/hooks/useEditorSaveGuards';
import type { PanelState } from '@/features/files/usePanelStore';
import {
  useEditorSaveSession,
  type EditorSaveNodeType,
} from '@/features/files/hooks/useEditorSaveSession';
import { getMcpEndpoint, type McpEndpoint } from '@/client/application/access/mcpEndpoints';
import type { TableData } from '@/client/application/projects/catalog';
import dynamic from 'next/dynamic';
import { useCallback, useMemo } from 'react';
import useSWR from 'swr';

const PanelLoading = () => <PageLoading variant='fill' />;

const VersionHistoryPanel = dynamic(
  () =>
    import('@/components/editors/VersionHistoryPanel').then(m => ({
      default: m.VersionHistoryPanel,
    })),
  { ssr: false, loading: PanelLoading }
);
const McpConfigPanel = dynamic(
  () => import('@/features/files/components/McpConfigPanel').then(m => ({ default: m.McpConfigPanel })),
  { ssr: false, loading: PanelLoading }
);

export interface EditorTarget {
  path: string;
  value: string;
}

interface DataPageRightPanelProps {
  readonly editorTarget: EditorTarget | null;
  readonly isEditorFullScreen: boolean;
  readonly panelState: PanelState;
  readonly projectId: string;
  readonly activeNodeId?: string;
  readonly currentTableData?: TableData;
  /** Redesign 2026-05-02: current canonical URL path (empty string for root). */
  readonly currentScopePath: string;
  readonly onClose: () => void;
  onEditorClose: () => void;
  onEditorSave: (newValue: string) => Promise<void>;
  onToggleEditorFullScreen: () => void;
  onRollbackComplete: () => void;
  onOpenPanel: (panel: PanelState) => void;
  onDataUpdate: () => Promise<void>;
}

export function DataPageRightPanel({
  editorTarget,
  isEditorFullScreen,
  panelState,
  projectId,
  activeNodeId,
  currentTableData,
  currentScopePath,
  onClose,
  onEditorClose,
  onEditorSave,
  onToggleEditorFullScreen,
  onRollbackComplete,
  onOpenPanel,
  onDataUpdate,
}: DataPageRightPanelProps) {
  usePublishActiveFile({ tableId: activeNodeId, tableData: currentTableData?.data, onDataUpdate });
  const documentFilePath = editorTarget?.path ?? '';
  const documentNodeType = useMemo<EditorSaveNodeType>(() => {
    const lower = documentFilePath.toLowerCase();
    if (
      lower.endsWith('.md') ||
      lower.endsWith('.markdown') ||
      lower.endsWith('.mdx')
    )
      return 'markdown';
    if (
      lower.endsWith('.json') ||
      lower.endsWith('.json5') ||
      lower.endsWith('.jsonc')
    )
      return 'json';
    return 'file';
  }, [documentFilePath]);
  const saveDocumentContent = useCallback(
    async (content: string) => {
      await onEditorSave(content);
    },
    [onEditorSave]
  );
  const documentSession = useEditorSaveSession({
    projectId,
    filePath: documentFilePath,
    serverContent: editorTarget?.value ?? '',
    nodeType: documentNodeType,
    saveContent: saveDocumentContent,
    skipDraftRestore: editorTarget === null,
  });
  useEditorSaveGuards({
    dirty: documentSession.dirty,
    save: documentSession.save,
    keyboardEnabled: editorTarget !== null,
  });
  const closeDocumentEditor = useCallback(() => {
    if (
      documentSession.dirty &&
      typeof window !== 'undefined' &&
      !window.confirm(
        'You have unsaved changes. Close this editor and discard the local draft?'
      )
    ) {
      return;
    }
    onEditorClose();
  }, [documentSession.dirty, onEditorClose]);

  // For access_list, the panel always tracks the *current file-tree
  // folder* (one-way: file tree → panel) so the user's reading context
  // stays in sync with whatever scope they're navigating into.
  //
  // For all other panel types, fall back to the previous "snapshot
  // nodeId at open time" behaviour so version history /
  // agent chat keep their sticky context.
  const panelScopePath =
    panelState.type === 'access_list'
      ? currentScopePath
      : panelState.type !== 'version_history' && panelState.nodeId !== undefined
        ? panelState.nodeId
        : currentScopePath;

  const panelMcpId =
    panelState.type === 'mcp_config' ? panelState.mcpEndpointId : undefined;
  const { data: mcpEndpointDetail } = useSWR<McpEndpoint>(
    panelMcpId ? ['mcp-endpoint-detail', panelMcpId] : null,
    () => getMcpEndpoint(panelMcpId!),
    { revalidateOnFocus: false }
  );

  const backToAccessList = () =>
    onOpenPanel({ type: 'access_list', nodeId: panelScopePath });

  const isPageSheet = !editorTarget && panelState.type !== 'none';

  return (
    <WorkspaceInspectorRegion
      visible={!!editorTarget || (
        panelState.type !== 'none'
        && panelState.type !== 'workspace_chat'
        && panelState.type !== 'access_list'
      )}
      onClose={editorTarget ? closeDocumentEditor : onClose}
      background={isPageSheet ? 'var(--po-canvas)' : 'var(--po-panel)'}
    >
      {editorTarget && (
        <DocumentEditor
          path={editorTarget.path}
          value={documentSession.content}
          dirty={documentSession.dirty}
          saveStatus={documentSession.status}
          saveError={documentSession.error}
          onChange={documentSession.onChange}
          onSave={documentSession.save}
          onDiscard={documentSession.discard}
          onClose={closeDocumentEditor}
          isFullScreen={isEditorFullScreen}
          onToggleFullScreen={onToggleEditorFullScreen}
        />
      )}

      {!editorTarget &&
        panelState.type === 'version_history' &&
        panelState.nodeId && (
          <VersionHistoryPanel
            nodeId={panelState.nodeId}
            projectId={projectId}
            onClose={onClose}
            onRollbackComplete={onRollbackComplete}
          />
        )}

      {!editorTarget &&
        panelState.type === 'mcp_config' &&
        panelState.mcpEndpointId && (
          <McpConfigPanel
            endpoint={mcpEndpointDetail}
            onClose={onClose}
            onBack={backToAccessList}
          />
        )}

    </WorkspaceInspectorRegion>
  );
}
