'use client';

import { createContext, useContext, type ReactNode } from 'react';
import useSWR from 'swr';
import { refreshDeployment } from '@/client/application/deployment';
import { limitedDeployment, type DeploymentCapabilities } from '@/lib/deployment';

// Embedded views without the Next root retain their existing host contract.
// The application root always supplies an explicit value, including on failure.
const Context = createContext<DeploymentCapabilities>({
  cloudComputers: true, personalComputers: true, cloudScreen: true, isolatedAgents: true,
  billing: true, inference: 'managed', screenRelay: true,
});
export const useDeployment = () => useContext(Context);

export function DeploymentProvider({ initial, children }: {
  initial: DeploymentCapabilities | null; children: ReactNode;
}) {
  const { data } = useSWR('deployment-capabilities', refreshDeployment, {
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
