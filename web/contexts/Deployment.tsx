'use client';

import { createContext, useCallback, useContext, useRef, type ReactNode } from 'react';
import useSWR from 'swr';
import {
  directoryOwners, directoryState, refreshDeployment, type DirectoryState,
} from '@/client/application/deployment';
import { limitedDeployment, type DeploymentCapabilities, type DeploymentSnapshot } from '@/lib/deployment';

interface DeploymentContext {
  capabilities: DeploymentCapabilities;
  directories?: DeploymentSnapshot['directories'];
  state: DirectoryState;
  retry: () => void;
  checking: boolean;
}

// Embedded views without the Next root retain their existing host contract.
// The application root always supplies an explicit value, including on failure.
const Context = createContext<DeploymentContext>({
  capabilities: {
    cloudComputers: true, personalComputers: true, cloudScreen: true, isolatedAgents: true,
    billing: true, inference: 'managed', screenRelay: true,
  },
  directories: 'both', state: 'ready', checking: false, retry: () => {},
});

export const useDeployment = () => useContext(Context).capabilities;

export function useComputerDirectory(owner: string | null) {
  const { directories, state } = useContext(Context);
  return { ...directoryOwners(directories, owner), state };
}

export function useDirectoryStatus() {
  const { state, checking, retry } = useContext(Context);
  return { state, checking, retry };
}

export function DeploymentProvider({ initial, children }: {
  initial: DeploymentSnapshot | null; children: ReactNode;
}) {
  const published = useRef(initial?.source === 'published');
  // SWR passes only its cache to the interval callback. On first paint the
  // server snapshot is fallbackData and the browser cache is still empty.
  const refreshInterval = useCallback((cached?: DeploymentSnapshot) =>
    (cached ?? initial)?.source === 'legacy' ? 60_000 : 0, [initial]);
  const { data, error, isValidating, mutate } = useSWR('deployment-capabilities', () => refreshDeployment(published.current), {
    fallbackData: initial ?? undefined,
    revalidateOnMount: !initial,
    revalidateOnFocus: true,
    revalidateOnReconnect: true,
    focusThrottleInterval: 10_000,
    refreshInterval,
    // A long outage must not strand an open workspace. Override the global
    // retry limit and let SWR back off with jitter while visible and online.
    errorRetryCount: undefined,
    errorRetryInterval: 2_000,
    onSuccess: snapshot => { if (snapshot.source === 'published') published.current = true; },
  });
  const value = {
    capabilities: data?.capabilities ?? limitedDeployment,
    directories: data?.directories,
    state: directoryState(data, !!error),
    checking: isValidating,
    retry: () => { void mutate().catch(() => {}); },
  };
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function DeploymentFeature({ name, children }: {
  name: Exclude<keyof DeploymentCapabilities, 'inference'>; children: ReactNode;
}) {
  return useDeployment()[name] ? children : null;
}
