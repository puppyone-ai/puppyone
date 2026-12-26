import { useCallback, useEffect, useState } from 'react';
import type { PersonalSession } from '@/client/application/personal/session';
import type { Run } from '@/client/application/personal/directory';
import { historyFor } from '@/client/application/personal/resources';
import { followRun, liveRun, readRuns } from '@/client/application/personal/runStream';

type Preview = { id: string; read: Promise<Run[]>; snapshot?: Run[]; expires: number };
const previews = new WeakMap<PersonalSession, Preview>();

// One speculative read per authenticated connection. Hovering over the
// list must never evict actual conversations from the history cache.
export function warmChat(client: PersonalSession, id: string) {
  const previous = previews.get(client);
  if (!id || historyFor(client).chats.peek(id) || (previous && (!previous.snapshot ||
      (previous.id === id && previous.expires > performance.now())))) return;
  const entry: Preview = { id, read: readRuns(client, id), expires: Infinity };
  previews.set(client, entry);
  void entry.read.then(snapshot => {
    entry.snapshot = snapshot;
    entry.expires = performance.now() + 3000;
  }, () => { if (previews.get(client) === entry) previews.delete(client); });
}

function preview(client: PersonalSession | undefined, id: string) {
  const entry = client && previews.get(client);
  return entry?.id === id && entry.expires > performance.now() ? entry : undefined;
}

// ConversationPane is keyed by session. Reconnects preserve the visible
// history, but the new transport must obtain its own authorized snapshot.
export function usePersonalRuns(client: PersonalSession | undefined, id: string) {
  const cache = client && historyFor(client).chats;
  const cached = cache?.peek(id) ?? preview(client, id)?.snapshot;
  const [runs, show] = useState<Run[]>(cached ?? []);
  const [pending, setPending] = useState(!!id && !cached);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState({ force: false });
  const refresh = useCallback(() => retry({ force: true }), []);
  const submitted = useCallback((run: Run) => {
    if (!cache) return;
    const history = cache.peek(run.sessionId) ?? [];
    const next = [...history.filter(item => item.id !== run.id), run];
    cache.put(run.sessionId, next);
    if (id === run.sessionId) {
      show(next);
      if (liveRun(run)) retry({ force: false });
    }
  }, [cache, id]);

  useEffect(() => {
    if (!client || !id || !cache) return;
    let live = true;
    let stop: (() => void) | undefined;
    let frame = 0;
    let latest: Run | undefined;
    const apply = (snapshot: Run[]) => {
      if (!live) return;
      show(snapshot);
      fail(false);
      setPending(false);
      const tail = snapshot.at(-1);
      if (!liveRun(tail)) return;
      // Retain every immutable history object. Combine bursts of pushes
      // into one React update per paint, and flush before leaving the chat.
      const history = snapshot.slice(0, -1);
      let lastPaint = -Infinity;
      const flush = () => {
        frame = 0;
        if (!latest) return;
        const next = [...history, latest];
        latest = undefined;
        cache.put(id, next);
        if (live) show(next);
      };
      const paint = (now: number) => {
        // Match Desktop's 24 ms coalescing window on high-refresh screens.
        if (now - lastPaint < 24) { frame = requestAnimationFrame(paint); return; }
        lastPaint = now;
        flush();
      };
      const cancel = followRun(client, tail, run => {
        latest = run;
        if (!liveRun(run)) {
          cancelAnimationFrame(frame);
          flush();
        } else if (!frame) frame = requestAnimationFrame(paint);
      }, () => fail(true));
      stop = () => {
        cancel();
        cancelAnimationFrame(frame);
        flush();
      };
    };
    const existing = cache.peek(id);
    const warm = preview(client, id);
    if (warm) previews.delete(client);
    if (existing && !attempt.force && liveRun(existing.at(-1))) apply(existing);
    else {
      const read = () => !attempt.force && warm ? warm.read : readRuns(client, id);
      void cache.read(id, read, attempt.force).then(apply, () => {
        if (live) { fail(true); setPending(false); }
      });
    }
    return () => { live = false; stop?.(); };
  }, [id, cache, client, attempt]);
  return { runs, submitted, failed, pending, refresh };
}
