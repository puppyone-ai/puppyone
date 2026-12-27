import { currentLogin, loginRevision } from '../../bindings/loginLease';
import { accountEnvironment } from '../preferences';
import type { ProjectInfo } from './catalog';

// The lifetime encloses every account-owned query, including the classic IDE.
// A token refresh preserves the cache. A fresh login, even by the same user,
// gets a new one. No credentials or access tokens are part of the key.
export function loginCacheKey(userId: string | null) {
  return JSON.stringify([accountEnvironment(), userId, loginRevision()]);
}

export function projectListKey(org: string | null | undefined, owner: string | null) {
  return owner && org ? ['projects', org, owner] as const : null;
}

export function projectKey(project: string | null | undefined, owner: string | null) {
  return owner && project ? ['project', project, owner] as const : null;
}

// Supersede the last authorized snapshot on a definitive rejection. Keeping
// only a separate error flag would resurrect the list on a subsequent timeout.
export class RejectedDirectory {
  // A parent scope can be withdrawn without an error from this endpoint.
  constructor(readonly error?: Error) {}
}

// The SWR provider belongs to one login. A narrow invalidation additionally
// checks the owner and affects only removed memberships, never a normal switch.
export function obsoleteDirectoryKey(key: unknown, owner: string, memberships?: ReadonlySet<string>) {
  if (!Array.isArray(key)) return false;
  const [kind, first, second] = key;
  if (kind === 'projects' && second === owner) return !memberships?.has(first);
  return kind === 'org-members' && first === owner && memberships !== undefined && !memberships.has(second);
}

export function bindDirectory<T>(read: () => Promise<T>) {
  const login = currentLogin();
  return async (): Promise<T | RejectedDirectory> => {
    login.throwIfAborted();
    try {
      const result = await read();
      login.throwIfAborted();
      return result;
    } catch (error) {
      login.throwIfAborted();
      const status = (error as { status?: number } | null)?.status;
      if (status === 401 || status === 403 || status === 404 || status === 410) {
        return new RejectedDirectory(error instanceof Error ? error : new Error('Directory unavailable'));
      }
      throw error;
    }
  };
}

export function includeProject(
  current: ProjectInfo[] | RejectedDirectory | undefined, org: string, project: ProjectInfo,
) {
  if (current instanceof RejectedDirectory || org !== project.org_id) return current;
  return [project, ...(current ?? []).filter(row => row.id !== project.id)];
}
