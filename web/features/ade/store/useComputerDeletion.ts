import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { deleteProject } from '@/client/application/projects/catalog';
import { useProjectMutations } from '@/lib/hooks/useDirectory';
import { adeT } from '../i18n';
import type { CloudMachineCatalogItem } from '../types';
import { deleteBlocker } from './machineCatalog';

type Request = { userId: string; orgId: string; id: string };

/** Keep both entry points bound to the original computer and login. A fresh
 * listing can revoke a pending confirmation, never silently retarget it. */
export function useComputerDeletion(options: {
  userId: string | null;
  orgId: string | null;
  machines: CloudMachineCatalogItem[];
  machinesLoading: boolean;
  machinesError: string | null;
  discoveryFailed: boolean;
  onDeleted: (id: string) => void;
}) {
  const { userId, orgId, machines, onDeleted } = options;
  const { removeProjectCache } = useProjectMutations();
  const [requested, setRequested] = useState<Request | null>(null);
  const live = useRef<Request | null>(null);
  const submitting = useRef(new Set<string>());

  const requestComputerDeletion = useCallback((machine: CloudMachineCatalogItem | null) => {
    if (machine && submitting.current.has(machine.id)) return;
    setRequested(machine && userId && orgId && machine.orgId === orgId
      ? { userId, orgId, id: machine.id } : null);
  }, [userId, orgId]);
  const candidate = requested && requested.userId === userId && requested.orgId === orgId
    ? machines.find(m => m.id === requested.id && m.orgId === orgId) : null;
  const deleteTarget = candidate && !deleteBlocker(candidate, options) ? candidate : null;
  useLayoutEffect(() => {
    live.current = deleteTarget ? requested : null;
    if (requested && !deleteTarget) setRequested(null);
    return () => { live.current = null; };
  }, [requested, deleteTarget]);

  const confirmComputerDeletion = useCallback(async () => {
    if (!requested || live.current !== requested) return;
    const { id, orgId: owner } = requested;
    if (submitting.current.has(id)) return;
    submitting.current.add(id);
    try {
      const result = await deleteProject(id);
      if (result?.project_id !== id || !['pending', 'running', 'completed'].includes(result.status)) {
        throw new Error(adeT('dr.deleteMachineFailed'));
      }
      // The server has accepted deletion. A failed refresh must not offer
      // to submit it again. Invalidate only this account's original list.
      void removeProjectCache(owner, id).catch(() => {});
      if (live.current !== requested) return;
      onDeleted(id);
      setRequested(current => current === requested ? null : current);
    } finally {
      submitting.current.delete(id);
    }
  }, [requested, onDeleted, removeProjectCache]);

  return { requestComputerDeletion, deleteTarget, confirmComputerDeletion };
}
