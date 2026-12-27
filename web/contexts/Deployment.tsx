'use client';

import { createContext, useCallback, useContext, useEffect, useRef, type ReactNode } from 'react';
import useSWR, { useSWRConfig } from 'swr';
import {
  deploymentRetryDelay, directoryOwners, directoryState, refreshDeployment, type DirectoryState,
} from '@/client/application/deployment';
import { limitedDeployment, type DeploymentCapabilities, type DeploymentSnapshot } from '@/lib/deployment';

interface DeploymentContext {
  capabilities: DeploymentCapabilities;
  directories?: DeploymentSnapshot['directories'];
  state: DirectoryState;
  retry: () => void;
  checking: boolean;
}

// An unmounted or still initializing deployment cannot enable remote features.
const Context = createContext<DeploymentContext>({
  capabilities: limitedDeployment, state: 'loading', checking: false, retry: () => {},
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
  const { cache } = useSWRConfig();
  const retryTimer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(retryTimer.current), []);
  // Fallback data is not in SWR's cache on the first paint.
  const refreshInterval = useCallback((cached?: DeploymentSnapshot) =>
    (cached ?? initial)?.refreshAfterMs ?? 0, [initial]);
  const { data, error, isValidating, mutate } = useSWR('deployment-capabilities', key => {
    // Reuse the last public decision even when this provider remounts.
    return refreshDeployment(cache.get(key)?.data ?? initial);
  }, {
    fallbackData: initial ?? undefined,
    revalidateOnMount: !initial,
    revalidateOnFocus: true,
    revalidateOnReconnect: true,
    // Share the in-flight read, but never satisfy a reconnect with a completed
    // response from before the outage. Focus events have their own throttle.
    dedupingInterval: 0,
    focusThrottleInterval: 10_000,
    refreshInterval,
    errorRetryCount: undefined,
    onSuccess: () => clearTimeout(retryTimer.current),
    onErrorRetry(_error, _key, config, revalidate, options) {
      clearTimeout(retryTimer.current);
      const delay = deploymentRetryDelay(options.retryCount) ?? config.errorRetryInterval;
      const retry = () => {
        if (config.isVisible() && config.isOnline()) void revalidate(options);
        else retryTimer.current = setTimeout(retry, delay);
      };
      retryTimer.current = setTimeout(retry, delay);
    },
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
