'use client';

import { useContext, useEffect, useLayoutEffect, useState, useSyncExternalStore } from 'react';
import { EditorSessionContext } from './editor/EditorSessionProvider';
import { createEditorSessionRegistry, type UseManualSaveOptions } from './editor/session';
import type { SaveStatus } from '@/lib/editorSave';

export interface UseManualSaveResult<T> {
  /** The current local value — what the editor binds against. */
  draft: T;
  /** Mutate the draft. Marks dirty and writes to localStorage. */
  setDraft: (next: T) => void;
  /** Coarse status enum the UI renders against. */
  status: SaveStatus;
  /** Convenience: `status === 'dirty' || status === 'error'`. */
  dirty: boolean;
  /** Last save error. Cleared on edit, discard, or a new save attempt. */
  error: string | null;
  /** Trigger a save. No-op if not dirty (avoids accidental double-
   *  commit on Cmd+S spam). */
  save: () => Promise<void>;
  /** Throw away the draft and revert to `serverContent`. */
  discard: () => void;
  /** True iff the current `draft` was hydrated from localStorage on
   *  mount (rather than from `serverContent`). The UI can read this
   *  to show a "draft restored" banner. */
  hasRestoredDraft: boolean;
  /** Dismiss the restored-draft banner without changing state.
   *  Doesn't clear the draft — the user is implicitly accepting
   *  it as their working copy. */
  acknowledgeRestoredDraft: () => void;
  /** When the local draft was written (via setDraft) or restored
   *  from disk. `null` while clean. Drives "Last edited Xs ago"
   *  copy. */
  lastEditedAt: number | null;
  /** When the last successful save landed. `null` until the first
   *  successful save. Drives "Last saved Xs ago" copy. */
  lastSavedAt: number | null;
}

/** Subscribe to a file-owned session. Unmounting an editor only detaches its
 * subscription; writes finish against their captured file and draft snapshot. */
export function useManualSave<T>(options: UseManualSaveOptions<T>): UseManualSaveResult<T> {
  const shared = useContext(EditorSessionContext);
  const [local] = useState(() => createEditorSessionRegistry());
  const registry = shared ?? local;
  const session = registry.get(options);
  const snapshot = useSyncExternalStore(session.subscribe, session.getSnapshot, session.getSnapshot);
  useLayoutEffect(() => { session.configure(options); registry.prune(); });
  useEffect(() => {
    const flush = () => session.flush();
    const visibility = () => { if (document.visibilityState === 'hidden') flush(); };
    window.addEventListener('pagehide', flush);
    document.addEventListener('visibilitychange', visibility);
    return () => {
      flush();
      window.removeEventListener('pagehide', flush);
      document.removeEventListener('visibilitychange', visibility);
    };
  }, [session]);
  return { ...snapshot, draft: session.preview(options), ...session.actions, dirty: snapshot.status === 'dirty' || snapshot.status === 'error' };
}
