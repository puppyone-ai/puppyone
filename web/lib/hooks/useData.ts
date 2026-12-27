/**
 * SWR 数据请求 Hooks
 *
 * 提供缓存、去重、自动重新验证的数据请求能力
 */

import useSWR from 'swr';
import { useAuth } from '@/contexts/AccountProvider';
import { useDirectory } from './useDirectory';
import { projectKey, projectListKey } from '@/client/application/projects/directory';
import { useWorkspaceFiles } from '@/lib/hooks/useWorkspaceFiles';
import { useMemo } from 'react';
import { workspaceKeys } from '@/lib/queryKeys';
import { readState } from '@/lib/queryState';
import {
  getProjects,
  getProject,
  getTable,
  getOrphanTables,
  type ProjectInfo,
  type TableData,
  type TableInfo,
} from '@/client/application/projects/catalog';
import {
  getToolsByProjectId,
  getToolsByPath,
  type Tool,
} from '@/client/application/access/mcp';
import {
  directChildrenOf,
  listDir,
  normalizeTreePath,
  sortNodes,
  type NodeInfo,
} from '@/client/application/repository/published';
import { listSynchronizeProviders as getConnectorSpecs, type SynchronizeProviderSpec as ConnectorSpec } from '@/client/application/imports/synchronize';

// Shared immutable-by-convention fallback: effect dependencies must not
// change identity merely because a disabled/pending query has no payload.
const EMPTY_TOOLS: Tool[] = [];
const EMPTY_PROJECTS: ProjectInfo[] = [];
const EMPTY_NODES: NodeInfo[] = [];

// SWR 配置：关闭自动重新验证，依赖手动刷新
const defaultConfig = {
  revalidateOnFocus: false, // 窗口聚焦时不自动刷新
  revalidateOnReconnect: false, // 网络恢复时不自动刷新
  dedupingInterval: 30000, // 30秒内相同请求去重
  errorRetryCount: 2, // 错误重试次数
};

// A caller can narrow the active account (e.g. when deployment discovery is
// pending). It cannot select another account or issue a scope-less list read.
export function useProjects(orgId: string | null | undefined, accountId?: string | null) {
  const { userId } = useAuth();
  const key = projectListKey(orgId, accountId === undefined || accountId === userId ? userId : null);
  const { data, error, mutate: revalidate } = useDirectory(key, () => getProjects(orgId ?? undefined));
  const status = readState(!!key, data, error);

  return {
    projects: data ?? EMPTY_PROJECTS,
    status,
    hasLoaded: status === 'ready',
    isLoading: status === 'loading',
    error,
    refresh: revalidate,
  };
}

/**
 * 获取单个项目详情。
 *
 * Used by project routes as the URL-level source of truth. This keeps a
 * refreshed `/projects/:projectId/...` page stable even before the selected
 * organization's project list has finished hydrating.
 */
export function useProject(projectId?: string | null) {
  const { userId } = useAuth();
  const { data, error, isLoading, mutate: revalidate } =
    useDirectory(projectKey(projectId, userId), () => getProject(projectId!));

  return {
    project: data ?? null,
    isLoading,
    error,
    refresh: revalidate,
  };
}

/**
 * 获取单个表数据
 *
 * @param projectId 项目 ID
 * @param tableId 表 ID (可选，为空时不请求)
 *
 * - 按需加载：只有 tableId 存在时才请求
 * - 自动缓存：相同 tableId 共享数据
 */
export function useTable(projectId: string, tableId: string | undefined) {
  const {files, identity, ready} = useWorkspaceFiles();
  const {
    data,
    error,
    isLoading,
    mutate: revalidate,
  } = useSWR<TableData>(
    // key: 只有 tableId 存在时才请求
    tableId && ready ? ['table', projectId, tableId, ...(identity === 'published' ? [] : [identity])] : null,
    () => getTable(projectId, tableId!, files),
    {
      ...defaultConfig,
      dedupingInterval: 10000, // 表数据 10 秒去重
      keepPreviousData: false, // Never expose another file's data under this identity.
    }
  );

  return {
    tableData: data,
    isLoading,
    error,
    refresh: revalidate,
  };
}

/**
 * 获取裸 Table 列表（不属于任何 Project）
 */
export function useOrphanTables() {
  const {
    data,
    error,
    isLoading,
    mutate: revalidate,
  } = useSWR<TableInfo[]>('orphan-tables', getOrphanTables, defaultConfig);

  return {
    orphanTables: data ?? [],
    isLoading,
    error,
    refresh: revalidate,
  };
}

/**
 * Fetch directory listing for a given path (SWR cached).
 *
 * - Global cache: ExplorerSidebar / GridView / ListView share same data
 * - Keep only the same identity's cached snapshot while revalidating.
 */
export function useTreeDir(projectId: string, dirPath: string | null | undefined) {
  const {files, identity, ready} = useWorkspaceFiles();
  const normalizedPath = normalizeTreePath(dirPath);
  const key = projectId && ready ? ['tree', projectId, normalizedPath, ...(identity === 'published' ? [] : [identity])] : null;
  const {
    data,
    error,
    isValidating,
    mutate: revalidate,
  } = useSWR<NodeInfo[]>(
    key,
    // Normalize the order at the fetcher boundary so that *whatever* the
    // backend returns ends up in canonical UI order in the SWR cache. This
    // keeps folder order stable at the fetcher boundary; see `sortNodes` for
    // the full rationale.
    () => files.listDir(projectId, normalizedPath)
      .then(r => sortNodes(directChildrenOf(r.nodes, normalizedPath))),
    {
      ...defaultConfig,
      dedupingInterval: 30000,
      keepPreviousData: false,
    }
  );
  const status = readState(Boolean(projectId), data, error);

  return {
    nodes: data ?? EMPTY_NODES,
    status,
    hasLoaded: status === 'ready',
    isLoading: status === 'loading',
    isValidating,
    error,
    refresh: revalidate,
  };
}

/** Use the current directory-backed content listing. */
export function useContentNodes(projectId: string, parentPath: string | null | undefined) {
  return useTreeDir(projectId, parentPath);
}

/**
 * Project explorer and main folder content are two views over the same path
 * listing. Share the canonical per-path SWR cache so mounting both panes does
 * not issue duplicate `/ls` requests. Expansion and selection remain local UI
 * state in the explorer components; they do not belong in the data cache.
 */
export function useExplorerTreeDir(projectId: string, dirPath: string | null | undefined) {
  return useTreeDir(projectId, dirPath);
}

export function useExplorerRootNodes(projectId: string) {
  const { nodes, isLoading, error, refresh } = useExplorerTreeDir(projectId, '');
  return {
    rootNodes: nodes,
    isLoading,
    error,
    refresh,
  };
}

/**
 * 获取指定路径的 Tools（使用后端直接过滤）
 *
 * @param path version path (可选，为空时不请求)
 *
 * - 按需加载：只有 path 存在时才请求
 * - 后端过滤：直接调用 /api/v1/tools/by-path/{path}
 * - 自动缓存：相同 path 共享数据
 */
export function useToolsByPath(path: string | undefined, projectId = '') {
  // Project-aware callers select from the authorized project resource, shared
  // with the Files layout. Changing a cache key alone cannot fix a path-only
  // backend query (the same path may exist in multiple projects).
  const projectQuery = useProjectTools(path && projectId ? projectId : undefined);
  const {
    data: tableTools,
    error,
    isLoading,
    mutate: revalidate,
  } = useSWR<Tool[]>(
    path && !projectId ? workspaceKeys.tools('', path) : null,
    () => getToolsByPath(path!),
    {
      ...defaultConfig,
      dedupingInterval: 10000,
      keepPreviousData: false,
    }
  );

  const scopedTools = useMemo(() => path ? projectQuery.tools.filter(tool => tool.path === path) : EMPTY_TOOLS,
    [path, projectQuery.tools]);
  if (projectId) return {
    tools: scopedTools,
    isLoading: projectQuery.isLoading,
    error: projectQuery.error,
    refresh: projectQuery.refresh,
  };

  return {
    tools: tableTools ?? EMPTY_TOOLS,
    isLoading,
    error,
    refresh: revalidate,
  };
}

/**
 * 获取指定项目下的所有 Tools（聚合所有节点）
 */
export function useProjectTools(projectId: string | undefined) {
  const {
    data,
    error,
    isLoading,
    mutate: revalidate,
  } = useSWR<Tool[]>(
    projectId ? ['tools-by-project', projectId] : null,
    () => getToolsByProjectId(projectId!),
    {
      ...defaultConfig,
      dedupingInterval: 30000,
      keepPreviousData: false,
    }
  );

  return {
    tools: data ?? EMPTY_TOOLS,
    isLoading,
    error,
    refresh: revalidate,
  };
}

/**
 * Connector specs from backend (source of truth for sync providers)
 */
export function useConnectorSpecs() {
  const { data, error, isLoading } = useSWR<ConnectorSpec[]>(
    'connector-specs',
    getConnectorSpecs,
    { ...defaultConfig, dedupingInterval: 300000 }
  );

  return { specs: data ?? [], isLoading, error };
}
