'use client';

import { useCallback, useMemo, useSyncExternalStore } from 'react';
import { accountEnvironment } from '@/client/application/preferences';
import { usePersonal } from '../personal/navigation';
import { useAdeRuntime } from './adeRuntime';

const changed = 'puppyone:sidebar-computers';
const empty = () => '';

function subscribe(notify: () => void) {
  window.addEventListener(changed, notify);
  window.addEventListener('storage', notify);
  return () => {
    window.removeEventListener(changed, notify);
    window.removeEventListener('storage', notify);
  };
}

function parse(raw: string): Set<string> {
  try {
    const items: unknown = JSON.parse(raw || '[]');
    if (Array.isArray(items)) return new Set(items.filter(item => typeof item === 'string'));
  } catch { /* A damaged preference cannot hide any computer. */ }
  return new Set();
}

/** Only change presentation. Never withdraw an open computer, its access or its chats. */
export function useComputerVisibility() {
  const { userId } = useAdeRuntime();
  const key = 'puppyone.ade.hidden.v1.' + JSON.stringify([accountEnvironment(), userId]);
  const snapshot = useCallback(() => {
    try { return userId && window.localStorage.getItem(key) || ''; }
    catch { return ''; }
  }, [key, userId]);
  const serialized = useSyncExternalStore(subscribe, snapshot, empty);
  const hidden = useMemo(() => parse(serialized), [serialized]);
  function setShown(id: string, shown: boolean) {
    if (!userId) return false;
    const next = parse(snapshot());
    if (shown) next.delete(id);
    else next.add(id);
    try {
      window.localStorage.setItem(key, JSON.stringify([...next]));
      window.dispatchEvent(new Event(changed));
      return true;
    } catch { return false; }
  }
  return { hidden, setShown };
}

export function useSidebarComputers() {
  const { machineRows } = useAdeRuntime();
  const { active } = usePersonal();
  const { hidden } = useComputerVisibility();
  const selected = active?.computer.deviceId;
  return useMemo(() => hidden.size ? machineRows.filter(row =>
    row.kind !== 'personal' || selected === row.computer.deviceId || !hidden.has(row.computer.deviceId),
  ) : machineRows, [hidden, machineRows, selected]);
}
