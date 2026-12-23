import { useCallback, useEffect, useState } from 'react';
import { apiRawRequest } from '@/lib/apiClient';

export interface PersonalHost {
  deviceId: string;
  registrationId: string;
  name: string;
  platform: 'darwin' | 'win32' | 'linux';
  status: 'online' | 'offline' | 'paused';
  folders: { id: string; name: string; writable: boolean; terminal: boolean; home?: boolean }[];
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
    const folders = readFolders(item.folders);
    hosts.set(deviceId, {
      deviceId, registrationId: item.id, name: item.name.trim(),
      platform: item.platform,
      status: hostStatus(item),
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

export function usePersonalHosts(owner: string | null) {
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision(value => value + 1), []);

  useEffect(() => {
    if (!owner) {
      setInventory(null);
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    let busy = false;
    let timer: number | undefined;
    const load = async () => {
      window.clearTimeout(timer);
      if (busy || document.hidden || signal.aborted) return;
      busy = true;
      let retry = true;
      try {
        const data = await apiRawRequest<unknown>('/api/v1/hosts', { signal, cache: 'no-store', timeoutMs: 12000 });
        const hosts = personalHosts(data);
        if (!signal.aborted) setInventory({ owner, hosts, failed: false });
      } catch (error) {
        if (signal.aborted) return;
        // Older/self-hosted servers can explicitly disable this optional API.
        retry = !(record(error) && error.status === 404);
        setInventory({ owner, hosts: [], failed: retry });
      } finally {
        busy = false;
        if (!signal.aborted && retry && !document.hidden) timer = window.setTimeout(load, 30000);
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
  }, [owner, revision]);

  const current = inventory?.owner === owner ? inventory : null;
  return { hosts: current?.hosts ?? empty, failed: !!current?.failed, loading: !!owner && !current, refresh };
}

function readFolders(raw: unknown) {
  const folders: PersonalHost['folders'] = [];
  for (const folder of Array.isArray(raw) ? raw : []) {
    if (!record(folder) || !uuid(folder.id) || folder.state !== 'active'
        || typeof folder.name !== 'string' || !folder.name.trim()
        || !Array.isArray(folder.capabilities) || !folder.capabilities.includes('folder.read')) continue;
    folders.push({
      id: folder.id, name: folder.name.trim(), home: folder.is_home === true,
      writable: folder.capabilities.includes('folder.write'),
      terminal: folder.capabilities.includes('folder.shell'),
    });
  }
  return folders;
}

function hostStatus(item: Record<string, unknown>) {
  if (item.state === 'paused' || item.inbound_paused === true) return 'paused';
  return item.online === true ? 'online' : 'offline';
}
