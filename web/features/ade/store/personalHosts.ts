import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { apiRawRequest } from '@/lib/apiClient';

export interface PersonalHost {
  deviceId: string;
  registrationId: string;
  name: string;
  platform: 'darwin' | 'win32' | 'linux';
  status: 'online' | 'offline' | 'paused' | 'loading';
  lastSeenAt?: number;
  screenDisabled?: boolean;
  folders: { id: string; name: string; writable: boolean; terminal: boolean; home?: boolean; agent?: boolean }[];
}

function lastSeenAt(value: unknown) {
  if (typeof value !== 'string' || !/^\d{4}-\d\d-\d\d[Tt ]\d\d:\d\d:\d\d(?:\.\d+)?(?:[zZ]|[+-]\d\d:\d\d)$/.test(value)) return;
  const time = Date.parse(value);
  return Number.isFinite(time) ? time : undefined;
}

// Desktop's hosts::presence rounds each unit before checking the next boundary.
export function lastOnlineTime(lang: string, seen: number, now: number) {
  const minutes = Math.round(Math.max(0, now - seen) / 60_000);
  const format = new Intl.RelativeTimeFormat(lang, { numeric: minutes ? 'always' : 'auto' });
  if (!minutes) return format.format(0, 'second');
  if (minutes < 60) return format.format(-minutes, 'minute');
  const hours = Math.round(minutes / 60);
  if (hours < 48) return format.format(-hours, 'hour');
  return format.format(-Math.round(hours / 24), 'day');
}

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value);
}

function uuid(value: unknown): value is string {
  return typeof value === 'string' && /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(value);
}

// This owner-scoped inventory is metadata only. A device identity is stable,
// while the address of a registration can change after reinstalling Desktop.
export function personalHosts(payload: unknown): PersonalHost[] {
  if (!record(payload) || !Array.isArray(payload.devices)) throw new Error('Invalid host inventory');
  const hosts = new Map<string, PersonalHost | null>();
  for (const item of payload.devices) {
    if (!record(item) || item.managed_by != null || !uuid(item.id)
        || (item.registration_id != null && item.registration_id !== item.id)
        || (item.state !== 'active' && item.state !== 'paused')
        || typeof item.name !== 'string' || !item.name.trim()
        || (item.platform !== 'darwin' && item.platform !== 'win32' && item.platform !== 'linux')) continue;
    const id = item.device_id ?? item.id;
    // Also reject vm:<project> if the optional managed_by enrichment failed.
    if (!uuid(id)) continue;
    const deviceId = id.toLowerCase();
    if (hosts.has(deviceId)) {
      hosts.set(deviceId, null);
      continue;
    }
    const disabled = new Set(Array.isArray(item.client_disabled) ? item.client_disabled : []);
    const folders = disabled.has('files') ? [] : readFolders(item.folders, disabled);
    hosts.set(deviceId, {
      deviceId, registrationId: item.id, name: item.name.trim(),
      platform: item.platform,
      ...(disabled.has('screen')
        ? { screenDisabled: true } : {}),
      status: hostStatus(item),
      lastSeenAt: lastSeenAt(item.last_seen_at),
      folders,
    });
  }
  return [...hosts.values()].filter((host): host is PersonalHost => host !== null);
}

interface Inventory {
  owner: string;
  hosts: PersonalHost[];
  failed: boolean;
}

const empty: PersonalHost[] = [];

// Tab-local paint hints only. Never deserialize connection status or grants.
const hintKey = (owner: string) => 'puppyone.ade.devices.v1.' + owner;
const hintLifetime = 15 * 60_000;

function rememberIcons(owner: string, hosts: PersonalHost[]) {
  try {
    if (!hosts.length) return sessionStorage.removeItem(hintKey(owner));
    const devices = hosts.map(({ deviceId, registrationId, name, platform }) =>
      ({ device_id: deviceId, id: registrationId, name, platform }));
    sessionStorage.setItem(hintKey(owner), JSON.stringify({ time: Date.now(), devices }));
  } catch { /* Storage is optional. */ }
}

function readIcons(owner: string | null): PersonalHost[] {
  if (!owner) return empty;
  try {
    const hints: unknown = JSON.parse(sessionStorage.getItem(hintKey(owner)) ?? 'null');
    if (!record(hints) || typeof hints.time !== 'number' || !Array.isArray(hints.devices)) return empty;
    const age = Date.now() - hints.time;
    if (age < 0 || age > hintLifetime) return empty;
    const devices = hints.devices.filter(record).map(({ device_id, id, name, platform }) =>
      ({ device_id, id, name, platform, state: 'active' }));
    return personalHosts({ devices }).map(host => ({ ...host, status: 'loading' }));
  } catch { return empty; }
}

export function transientInventoryFailure(error: unknown) {
  const status = record(error) ? error.status : undefined;
  return typeof status !== 'number' || !status || status >= 500 || [408, 425, 429, 499].includes(status);
}

export function usePersonalHosts(owner: string | null) {
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const icons = useMemo(() => readIcons(owner), [owner]);
  const previousOwner = useRef(owner);
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision(value => value + 1), []);

  useEffect(() => {
    if (previousOwner.current && previousOwner.current !== owner) rememberIcons(previousOwner.current, empty);
    previousOwner.current = owner;
    if (!owner) {
      setInventory(null);
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    let busy = false;
    let failures = 0;
    let timer: number | undefined;
    const load = async () => {
      window.clearTimeout(timer);
      if (busy || document.hidden || signal.aborted) return;
      busy = true;
      let next = 30000;
      try {
        const data = await apiRawRequest<unknown>('/api/v1/hosts', { signal, cache: 'no-store', timeoutMs: 12000 });
        const hosts = personalHosts(data);
        if (signal.aborted) return;
        failures = 0;
        rememberIcons(owner, hosts);
        setInventory({ owner, hosts, failed: false });
      } catch (error) {
        if (signal.aborted) return;
        if (transientInventoryFailure(error)) {
          // A missed poll cannot revoke a registration or unmount a live workspace.
          next = Math.min(30000, 2000 * 2 ** failures++);
          setInventory(previous => previous?.owner === owner ? previous : { owner, hosts: icons, failed: true });
        } else {
          // An explicit denial or disabled API invalidates even the paint hints.
          const disabled = record(error) && error.status === 404;
          if (disabled) next = 0;
          rememberIcons(owner, empty);
          setInventory({ owner, hosts: empty, failed: !disabled });
        }
      } finally {
        busy = false;
        if (!signal.aborted && next && !document.hidden) timer = window.setTimeout(load, next);
      }
    };
    void load();
    document.addEventListener('visibilitychange', load);
    window.addEventListener('focus', load);
    window.addEventListener('online', load);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', load);
      window.removeEventListener('focus', load);
      window.removeEventListener('online', load);
    };
  }, [owner, revision, icons]);

  const current = inventory?.owner === owner ? inventory : null;
  return { hosts: current?.hosts ?? icons, failed: !!current?.failed, loading: !!owner && !current, refresh };
}

function readFolders(raw: unknown, disabled: ReadonlySet<unknown>) {
  const folders: PersonalHost['folders'] = [];
  for (const folder of Array.isArray(raw) ? raw : []) {
    if (!record(folder) || !uuid(folder.id) || folder.state !== 'active'
        || typeof folder.name !== 'string' || !folder.name.trim()
        || !Array.isArray(folder.capabilities) || !folder.capabilities.includes('folder.read')) continue;
    folders.push({
      id: folder.id, name: folder.name.trim(), home: folder.is_home === true,
      writable: folder.capabilities.includes('folder.write'),
      agent: !disabled.has('agent') && folder.capabilities.includes('folder.write') && folder.capabilities.includes('folder.agent'),
      terminal: !disabled.has('terminal') && folder.capabilities.includes('folder.write') && folder.capabilities.includes('folder.shell'),
    });
  }
  return folders;
}

function hostStatus(item: Record<string, unknown>) {
  if (item.state === 'paused' || item.inbound_paused === true) return 'paused';
  return item.online === true ? 'online' : 'offline';
}
