import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  type Inventory, empty, readIcons, rememberIcons, watchPersonalComputers,
} from '@/client/application/computers';

export function usePersonalComputers(owner: string | null) {
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const icons = useMemo(() => readIcons(owner), [owner]);
  const previousOwner = useRef(owner);
  const active = useRef<ReturnType<typeof watchPersonalComputers>>();
  const refresh = useCallback(() => { void active.current?.refresh(); }, []);

  useEffect(() => {
    if (previousOwner.current && previousOwner.current !== owner) rememberIcons(previousOwner.current, empty);
    previousOwner.current = owner;
    setInventory(null);
    if (!owner) return;
    const subscription = watchPersonalComputers(owner, setInventory);
    active.current = subscription;
    return () => {
      active.current = undefined;
      subscription.stop();
    };
  }, [owner]);

  const current = inventory?.owner === owner ? inventory : null;
  return { personalComputers: current?.personalComputers ?? icons, failed: !!current?.failed, loading: !!owner && !current, refresh };
}
