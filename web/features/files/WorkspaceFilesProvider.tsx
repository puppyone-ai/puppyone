'use client';

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import useSWR, {useSWRConfig} from 'swr';
import { getErrorCode } from '@/client/application/agent/errors';
import { billingMessage } from '@/client/application/files/openingFailure';
import { useAuth } from '@/contexts/AccountProvider';
import { observeWorkspace, resumeWorkspace } from '@/client/application/workspace';
import { createWorkspaceFiles, publishedFiles, workspaceStatus, type LiveWorkspace } from '@/client/application/files/live';
import { WorkspaceFilesContext as Context } from '@/lib/hooks/useWorkspaceFiles';

function workspaceMessage(state: string) {
  if (state === 'retained' || state === 'cleanup_pending') return 'Your workspace needs recovery before you can edit again.';
  if (state === 'paused') return 'Your workspace is paused.';
  if (state === 'retired') return 'Open your workspace to start editing.';
  return 'Preparing your workspace…';
}

async function readEvents(response: Response, signal: AbortSignal, event: (text: string) => boolean) {
  if (!response.ok || !response.body) throw new Error('Workspace updates unavailable');
  const reader = response.body.getReader(), decoder = new TextDecoder();
  // Cloud sends a heartbeat every ten seconds. Recover from silent sockets too.
  const expire = () => { void reader.cancel().catch(() => {}); };
  let timeout = setTimeout(expire, 25_000);
  let buffered = '';
  try {
    while (!signal.aborted) {
      const {done, value} = await reader.read();
      if (done) return;
      buffered += decoder.decode(value, {stream: true});
      if (buffered.length > 32768) throw new Error('Invalid workspace update');
      let end;
      while ((end = buffered.indexOf('\n\n')) >= 0) {
        const frame = buffered.slice(0, end); buffered = buffered.slice(end + 2);
        if (!event(frame)) return;
        clearTimeout(timeout);
        timeout = setTimeout(expire, 25_000);
      }
    }
  } finally {
    clearTimeout(timeout);
    await reader.cancel().catch(() => {});
  }
}

export function WorkspaceFilesProvider({projectId, children}: {projectId: string; children: ReactNode}) {
  const {userId} = useAuth();
  const {mutate} = useSWRConfig();
  const [liveStream, setLiveStream] = useState<string | null>(null);
  const key = userId ? ['live-workspace', userId, projectId] : null;
  const refreshInterval = useCallback((value?: {workspace: LiveWorkspace | null}) => {
    const row = value?.workspace;
    const healthy = row?.project_id === projectId && row.state === 'running'
      && !row.operation?.pending && !row.operation?.error
      && liveStream === `${userId}:${row.id}:${row.generation}`;
    return healthy ? 30_000 : 3_000;
  }, [userId, projectId, liveStream]);
  const {data, error, mutate: refresh} = useSWR(key, () => workspaceStatus(projectId), {
    refreshInterval,
    revalidateOnFocus: true, keepPreviousData: false,
    refreshWhenHidden: false, refreshWhenOffline: false,
  });
  const workspace = data?.workspace ?? null;
  const [revision, setRevision] = useState(0);
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState<string>();
  const identity = workspace ? `${userId}:${workspace.id}:${workspace.generation}` : 'published';
  const files = useMemo(() => userId && workspace?.project_id === projectId ? createWorkspaceFiles(workspace) : publishedFiles,
    [workspace, userId, projectId]);

  const generation = workspace?.generation;
  const running = workspace?.state === 'running';
  const canResume = workspace?.state === 'paused' || workspace?.state === 'retired';
  useEffect(() => {
    if (!generation || !running) return;
    const controller = new AbortController();
    let retry: ReturnType<typeof setTimeout>;
    const invalidate = () => {
      setRevision(value => value + 1);
      void mutate(key => Array.isArray(key) && ['tree', 'table'].includes(key[0]) && key[1] === projectId);
    };
    let failures = 0;
    const connect = async () => {
      let received = false;
      try {
        const response = await observeWorkspace(projectId, generation, controller.signal);
        await readEvents(response, controller.signal, frame => {
          if (controller.signal.aborted || frame.startsWith('event: unavailable')) return false;
          if (!received) {
            received = true;
            failures = 0;
            setLiveStream(identity);
          }
          if (frame.startsWith('event: change')) invalidate();
          return true;
        });
      } catch {
        // Failed handshakes and clean EOF both return to fast polling.
      }
      if (controller.signal.aborted) return;
      setLiveStream(null);
      if (!failures && !document.hidden && navigator.onLine !== false) void refresh();
      const delay = Math.min(30_000, 3000 * 2 ** Math.min(failures++, 4));
      retry = setTimeout(() => { void connect(); }, delay);
    };
    void connect();
    return () => { controller.abort(); clearTimeout(retry); setLiveStream(null); };
  }, [identity, generation, running, projectId, refresh, mutate]);

  async function resume() {
    setOpening(true); setOpenError(undefined);
    try { await resumeWorkspace(projectId); await refresh(); }
    catch (error) { setOpenError(billingMessage(getErrorCode(error)) ?? (error instanceof Error ? error.message : String(error))); }
    finally { setOpening(false); }
  }
  return <Context.Provider value={{files, identity, revision, ready: Boolean(data) && !error, workspace}}>
    {workspace && workspace.state !== 'running' && <div role="status" className="px-4 py-2 text-sm">
      {billingMessage(workspace.operation?.error) ?? workspaceMessage(workspace.state)}
      {canResume && <button onClick={() => { void resume(); }} disabled={opening}>
        {opening ? 'Opening…' : 'Resume workspace'}
      </button>}{openError && <span role="alert"> {openError}</span>}
    </div>}
    {error && <div role="alert">Could not load workspace. <button onClick={() => { void refresh(); }}>Retry</button></div>}
    {children}
  </Context.Provider>;
}
