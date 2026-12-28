import { accountEnvironment } from './preferences';
import { currentLogin } from '../bindings/loginLease';
import { loadClient, loadedClient, type Client } from '../bindings/runtime';
import { raw } from '../cloud_access/api';

export interface PersonalComputerRow {
  deviceId: string;
  registrationId: string;
  name: string;
  platform: 'darwin' | 'win32' | 'linux' | '';
  status: 'online' | 'offline' | 'paused' | 'loading';
  lastSeenAt?: number;
  /** An outage cannot authorize a new channel or invalidate an established one. */
  catalogStale?: boolean;
  screenControlDisabled?: boolean;
  commandsEnabled?: boolean;
  screenDisabled?: boolean;
  folders: { id: string; revision?: string; name: string; writable: boolean; terminal: boolean; home?: boolean; agent?: boolean }[];
}

// Desktop's presence formatter rounds each unit before checking the next boundary.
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

function statusOf(error: unknown) {
  return record(error) && typeof error.status === 'number' ? error.status : 0;
}

export function transientInventoryFailure(error: unknown) {
  return loadedClient()?.transient_inventory_failure(statusOf(error)) ?? false;
}

function rows(list: InstanceType<Client['ComputerList']>): PersonalComputerRow[] {
  return JSON.parse(list.rows());
}

// Only an initialized binding can interpret catalog rows, including paint hints.
export function personalComputers(payload: unknown): PersonalComputerRow[] {
  const client = loadedClient();
  if (!client) throw new Error('client_unavailable');
  const list = new client.ComputerList();
  try {
    list.receive(list.begin()!, JSON.stringify(payload));
    return rows(list);
  } finally {
    list.free();
  }
}

export interface Inventory {
  owner: string;
  personalComputers: PersonalComputerRow[];
  failed: boolean;
}

export const empty: PersonalComputerRow[] = [];

// Tab-local paint hints only. Never deserialize connection status or grants.
const hintKey = (owner: string) => 'puppyone.ade.devices.v2.' + JSON.stringify([accountEnvironment(), owner]);
export const projectIconKey = (owner: string, org: string) =>
  'puppyone.ade.icons.v2.' + JSON.stringify([accountEnvironment(), owner, org]);
const hintLifetime = 15 * 60_000;

export function rememberIcons(owner: string, personalComputers: PersonalComputerRow[]) {
  try {
    if (!personalComputers.length) return sessionStorage.removeItem(hintKey(owner));
    const devices = personalComputers.map(({ deviceId, registrationId, name, platform }) =>
      ({ device_id: deviceId, id: registrationId, name, platform }));
    sessionStorage.setItem(hintKey(owner), JSON.stringify({ time: Date.now(), devices }));
  } catch { /* Storage is optional. */ }
}

export function readIcons(owner: string | null): PersonalComputerRow[] {
  if (!owner) return empty;
  try {
    const hints: unknown = JSON.parse(sessionStorage.getItem(hintKey(owner)) ?? 'null');
    if (!record(hints) || typeof hints.time !== 'number' || !Array.isArray(hints.devices)) return empty;
    const age = Date.now() - hints.time;
    if (age < 0 || age > hintLifetime) return empty;
    const devices = hints.devices.filter(record).map(({ device_id, id, name, platform }) =>
      ({ device_id, id, name, platform, state: 'active' }));
    return personalComputers({ devices }).map(host => ({ ...host, status: 'loading' }));
  } catch { return empty; }
}

// Each subscription is owned by one authenticated account. It is independent
// of local server settings and organization changes. Never reuse a directory
// after logout, even if the next login identifies the same user.
export function watchPersonalComputers(owner: string, publish: (snapshot: Inventory) => void) {
  const controller = new AbortController();
  const { signal } = controller;
  let list: InstanceType<Client['ComputerList']> | undefined;
  let failures = 0;
  let timer: number | undefined;
  let starting = false;

  async function initialize() {
    starting = true;
    try {
      const client = await loadClient();
      if (signal.aborted) return;
      return new client.ComputerList();
    } catch {
      if (!signal.aborted) publish({ owner, personalComputers: empty, failed: true });
      return;
    } finally {
      starting = false;
    }
  }

  function schedule(again: boolean, interval: number) {
    if (!signal.aborted && interval && !document.hidden) timer = window.setTimeout(refresh, again ? 0 : interval);
  }

  async function refresh() {
    window.clearTimeout(timer);
    if (starting || document.hidden || signal.aborted) return;
    if (!list) {
      const client = loadedClient();
      list = client ? new client.ComputerList() : await initialize();
    }
    if (!list || signal.aborted) return;
    const ticket = list.begin();
    if (ticket === undefined) return;
    let next = 30000;
    let again = false;
    let received = false;
    try {
      const payload = await raw<unknown>(['computers.list'], {
        signal, cache: 'no-store', timeoutMs: 12000,
      });
      if (signal.aborted) return;
      received = true;
      again = list.receive(ticket, JSON.stringify(payload));
      const personalComputers = rows(list);
      failures = 0;
      rememberIcons(owner, personalComputers);
      publish({ owner, personalComputers, failed: false });
    } catch (error) {
      if (signal.aborted) return;
      const status = statusOf(error);
      const code = record(error) && typeof error.code === 'string' ? error.code : '';
      // receive consumes the ticket even when the payload is invalid.
      if (!received) again = list.failed(ticket, status, code);
      if (list.retryable()) {
        next = Math.min(30000, 2000 * 2 ** failures++);
        const personalComputers = rows(list).map(row => ({ ...row, catalogStale: true }));
        publish({ owner, personalComputers: personalComputers.length ? personalComputers : readIcons(owner), failed: true });
      } else {
        const disabled = status === 404;
        if (disabled || list.retired()) next = 0;
        rememberIcons(owner, empty);
        publish({ owner, personalComputers: empty, failed: !disabled });
      }
    } finally {
      schedule(again, next);
    }
  }

  void refresh();
  document.addEventListener('visibilitychange', refresh);
  window.addEventListener('focus', refresh);
  window.addEventListener('online', refresh);
  const login = currentLogin();
  login.addEventListener('abort', stop, { once: true });
  return { refresh, stop };

  function stop() {
    login.removeEventListener('abort', stop);
    if (signal.aborted) return;
    controller.abort();
    window.clearTimeout(timer);
    document.removeEventListener('visibilitychange', refresh);
    window.removeEventListener('focus', refresh);
    window.removeEventListener('online', refresh);
    list?.free();
  }
}
