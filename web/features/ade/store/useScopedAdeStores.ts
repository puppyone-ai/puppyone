import { useLayoutEffect, useRef, useState } from 'react';
import { AdeScreenRuntime } from '@/client/application/screen/screenRuntime';
import { AdeHomeStore, type AdeWorkspaceView } from './homeStore';
import { AdeLibraryStore } from './libraryStore';
import { AdeMachinePool } from './machinePool';
import type { MachineCreationController } from './machineCreation';

function createAdeStores(userId: string | null, initialView: AdeWorkspaceView) {
  const library = new AdeLibraryStore(userId ?? 'anon');
  const pool = new AdeMachinePool(library, userId);
  const home = new AdeHomeStore(initialView);
  const screen = new AdeScreenRuntime(pool, userId);
  const creations = new Map<string | null, MachineCreationController>();
  return {
    userId, library, pool, home, screen, creations,
    dispose() {
      creations.forEach(controller => controller.dispose());
      screen.dispose();
      pool.dispose();
    },
  };
}

export function useScopedAdeStores(userId: string | null, initialView: AdeWorkspaceView) {
  // Route changes inside one account must not replace live workspaces.
  const [current, setCurrent] = useState(() => createAdeStores(userId, initialView));
  let stores = current;
  if (current.userId !== userId) {
    stores = createAdeStores(userId, initialView);
    setCurrent(stores);
  }
  // Only retire committed stores. An abandoned render must not disconnect
  // the active Screen. StrictMode immediately remounts the same instance.
  const committed = useRef<{ stores: typeof stores } | null>(null);
  useLayoutEffect(() => {
    const previous = committed.current?.stores;
    if (previous && previous !== stores) previous.dispose();
    const lease = { stores };
    committed.current = lease;
    return () => {
      queueMicrotask(() => {
        if (committed.current === lease) {
          stores.dispose();
          committed.current = null;
        }
      });
    };
  }, [stores]);
  return stores;
}
