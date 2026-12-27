'use client';

import { useState, type ReactNode } from 'react';
import { SWRConfig } from 'swr';
import { QueryOwner } from '@/lib/hooks/queryOwner';
import { loginCacheKey } from '@/client/application/projects/directory';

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
export function AccountQueries({ owner, children }: { owner: string | null; children: ReactNode }) {
  return (
    <QuerySession key={owner ? loginCacheKey(owner) : 'guest'}>
      <QueryOwner.Provider value={owner}>{children}</QueryOwner.Provider>
    </QuerySession>
  );
}
