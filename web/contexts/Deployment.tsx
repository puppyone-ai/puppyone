'use client';

import { createContext, useContext, type ReactNode } from 'react';
import useSWR from 'swr';
import { limitedDeployment, readDeployment, type DeploymentCapabilities } from '@/lib/deployment';

// Embedded views without the Next root retain their existing host contract.
// The application root always supplies an explicit value, including on failure.
const Context = createContext<DeploymentCapabilities>({
  cloudComputers: true, personalComputers: true, cloudScreen: true, isolatedAgents: true,
  billing: true, inference: 'managed', screenRelay: true,
});
export const useDeployment = () => useContext(Context);

async function refresh(url: string) {
  const response = await fetch(url, { cache: 'no-store', credentials: 'omit', redirect: 'error' });
  const next = response.ok && readDeployment(await response.json());
  if (!next) throw new Error('Deployment configuration unavailable');
  return next;
}

export function DeploymentProvider({ initial, children }: {
  initial: DeploymentCapabilities | null; children: ReactNode;
}) {
  const { data } = useSWR('/api/deployment', refresh, {
    fallbackData: initial ?? undefined,
    revalidateOnMount: !initial,
    revalidateOnFocus: true,
    revalidateOnReconnect: true,
    errorRetryCount: 3,
  });
  return <Context.Provider value={data ?? limitedDeployment}>{children}</Context.Provider>;
}

export function DeploymentFeature({ name, children }: {
  name: Exclude<keyof DeploymentCapabilities, 'inference'>; children: ReactNode;
}) {
  return useDeployment()[name] ? children : null;
}
