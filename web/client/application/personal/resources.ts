import type { PersonalSession } from '@/client/application/personal/session';
import type { Directory, Run } from './directory';
import type { Caller } from '@/client/application/personal/session';

// A single reader per key. Snapshots are memory-only and never reused after
// losing the authenticated transport. A forced read supersedes an older one.
export class SessionReads<T> {
  private snapshots = new Map<string, T>();
  private pending = new Map<string, Promise<T>>();

  constructor(private limit: number) {}

  peek(key: string) { return this.snapshots.get(key); }

  put(key: string, value: T) {
    this.pending.delete(key);
    this.snapshots.delete(key);
    this.snapshots.set(key, value);
    if (this.snapshots.size > this.limit) this.snapshots.delete(this.snapshots.keys().next().value!);
  }

  read(key: string, load: () => Promise<T>, force = false) {
    const existing = this.pending.get(key);
    if (existing && !force) return existing;
    const request = load().then(value => {
      if (this.pending.get(key) === request) this.put(key, value);
      return value;
    }).finally(() => {
      if (this.pending.get(key) === request) this.pending.delete(key);
    });
    this.pending.set(key, request);
    return request;
  }
}

const history = new WeakMap<PersonalSession, { directory: SessionReads<Directory>; chats: SessionReads<Run[]> }>();

export function historyFor(client: PersonalSession) {
  let value = history.get(client);
  if (!value) {
    value = { directory: new SessionReads<Directory>(1), chats: new SessionReads<Run[]>(6) };
    history.set(client, value);
  }
  return value;
}

type Link = { caller: Caller; client: PersonalSession; controller: AbortController };
type Idle = Link & { timer: ReturnType<typeof setTimeout> };

// Only previously opened folders may stay warm. No screen, polling or new
// connection is started for a background computer. Owned by PersonalRouter.
export class IdleLinks {
  private idle = new Map<string, Idle>();
  private allowed = new Set<string>();

  take(key: string) {
    const entry = this.idle.get(key);
    if (!entry) return;
    clearTimeout(entry.timer);
    this.idle.delete(key);
    if (!entry.controller.signal.aborted) return entry;
  }

  release(key: string, link: Link) {
    if (link.controller.signal.aborted) return;
    if (!this.allowed.has(key)) return link.controller.abort();
    this.take(key)?.controller.abort();
    if (this.idle.size >= 2) this.take(this.idle.keys().next().value!)?.controller.abort();
    const timer = setTimeout(() => this.take(key)?.controller.abort(), 60000);
    this.idle.set(key, { ...link, timer });
  }

  retain(allowed: Set<string>) {
    this.allowed = allowed;
    for (const key of this.idle.keys()) {
      if (!allowed.has(key)) this.take(key)?.controller.abort();
    }
  }
}
