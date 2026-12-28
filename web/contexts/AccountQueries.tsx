'use client';

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { usePathname } from 'next/navigation';
import { SWRConfig } from 'swr';
import { useComputerDirectory } from './Deployment';
import { useWithdrawDirectories } from '@/lib/hooks/useDirectory';
import { useAuth } from './AccountProvider';
import { taskStorageKey } from '@/lib/tasks/model';
import { QueryOwner } from '@/lib/hooks/queryOwner';
import { loginCacheKey } from '@/client/application/projects/directory';

function CatalogScope({ owner, children }: { owner: string | null; children: ReactNode }) {
  const { cloud } = useComputerDirectory(owner);
  const previous = useRef(cloud);
  const withdraw = useWithdrawDirectories();
  useEffect(() => {
    if (previous.current && !cloud) withdraw(previous.current);
    previous.current = cloud;
  }, [cloud, withdraw]);
  return <QueryOwner.Provider value={owner}>{children}</QueryOwner.Provider>;
}

function QuerySession({ children }: { children: ReactNode }) {
  // The same provider may be initialized twice during React Strict Mode replay.
  const [config] = useState(() => {
    const cache = new Map();
    return { provider: () => cache };
  });
  return <SWRConfig value={config}>{children}</SWRConfig>;
}

// A guest's login form must survive credential initialization. Once signed in,
// the lifetime covers the whole workspace, including task actions and queries.
export function AccountQueries({ children }: { children: ReactNode }) {
  const { userId, loginIntent } = useAuth();
  // A password recovery credential never owns workspace data. Keep its
  // confirmation mounted when the one-time session is revoked after success.
  const recovering = usePathname() === '/reset-password';
  const owner = recovering || (loginIntent && loginIntent.kind !== 'web') ? null : userId;
  const anonymousScope = recovering ? 'recovery' : 'guest';
  const scope = owner ? loginCacheKey(owner) : anonymousScope;
  // Observe both identities outside the keyed subtree.
  const previous = useRef(owner);
  useEffect(() => {
    const old = previous.current;
    previous.current = owner;
    try {
      sessionStorage.removeItem('etl_pending_tasks');
      if (old && old !== owner) sessionStorage.removeItem(taskStorageKey(old));
    } catch { /* Storage may be disabled. */ }
  }, [owner]);
  return (
    <QuerySession key={scope}>
      <CatalogScope owner={owner}>{children}</CatalogScope>
    </QuerySession>
  );
}
