'use client';

import { useEffect, useMemo, useRef, useSyncExternalStore } from 'react';
import { useAuth } from '@/contexts/AccountProvider';
import { chatCore } from '@/client/application/agent/presentation/chatCore';
import { WebAgentClient } from '@/client/application/agent/client';
import { WebAgentController, EMPTY_STATE } from '@/client/application/agent/controller';

const emptySubscribe = () => () => {};
const emptySnapshot = () => EMPTY_STATE;

export function useAgentWorkspace(projectId: string | undefined, agentId: string | null,
  onPublication: () => void, active = true) {
  const { userId, isAuthReady } = useAuth();
  const publication = useRef(onPublication); publication.current = onPublication;
  const key = JSON.stringify(['web-cloud-agent-v1', userId, projectId, agentId]);
  const controller = useMemo(() => isAuthReady && userId && projectId && agentId
    ? new WebAgentController(new WebAgentClient(projectId, agentId), key) : null,
  [isAuthReady, userId, projectId, agentId, key]);
  const state = useSyncExternalStore(controller?.subscribe ?? emptySubscribe,
    controller?.getSnapshot ?? emptySnapshot, emptySnapshot);
  useEffect(() => {
    if (!active || !controller) return;
    void chatCore.warm();
    return controller.observe(() => publication.current());
  }, [controller, active]);
  return { controller, state };
}
