import { describe, expect, it, vi } from 'vitest';
import { bindDirectory, includeProject, loginCacheKey, obsoleteDirectoryKey, RejectedDirectory } from '@/client/application/projects/directory';
import { observeLogin, retireLogin } from '@/client/bindings/loginLease';
import { isTaskCompletionKey } from '@/lib/tasks/invalidation';

describe('directory lifetime', () => {
  it('ignores late results, including a same-user sign-in, and never starts a retired read', async () => {
    observeLogin('a');
    const first = loginCacheKey('a');
    let finish!: (value: string[]) => void;
    const request = vi.fn(() => new Promise<string[]>(resolve => { finish = resolve; }));
    const read = bindDirectory(request);
    const inFlight = read();
    observeLogin('a');
    expect(loginCacheKey('a')).toBe(first);
    retireLogin();
    observeLogin('a');
    expect(loginCacheKey('a')).not.toBe(first);
    finish(['old']);
    await expect(inFlight).rejects.toMatchObject({ name: 'AbortError' });
    await expect(read()).rejects.toMatchObject({ name: 'AbortError' });
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('keeps different configured deployments separate', () => {
    const before = loginCacheKey('a');
    vi.stubEnv('NEXT_PUBLIC_API_URL', 'https://other.example');
    try { expect(loginCacheKey('a')).not.toBe(before); }
    finally { vi.unstubAllEnvs(); }
  });

  it.each([401, 403, 404, 410])('a late project creation cannot replace a %i denial', async status => {
    const denial = await bindDirectory(async () => { throw Object.assign(new Error('denied'), { status }); })();
    expect(denial).toBeInstanceOf(RejectedDirectory);
    expect(includeProject(denial, 'org', { id: 'new', name: 'New', org_id: 'org' })).toBe(denial);
  });

  it('invalidates only the current account’s withdrawn catalogs, even after switching spaces', () => {
    const remaining = new Set(['active']);
    expect(obsoleteDirectoryKey(['projects', 'lost', 'user'], 'user', remaining)).toBe(true);
    expect(obsoleteDirectoryKey(['org-members', 'user', 'lost'], 'user', remaining)).toBe(true);
    expect(obsoleteDirectoryKey(['projects', 'active', 'user'], 'user', remaining)).toBe(false);
    expect(obsoleteDirectoryKey(['projects', 'lost', 'other'], 'user', remaining)).toBe(false);
    expect(obsoleteDirectoryKey(['projects', 'active', 'user'], 'user')).toBe(true);
    expect(obsoleteDirectoryKey(['org-members', 'user', 'active'], 'user')).toBe(false);
    expect(obsoleteDirectoryKey(['project', 'file-project', 'user'], 'user')).toBe(false);
    expect(obsoleteDirectoryKey('deployment-capabilities', 'user')).toBe(false);
  });

  it('task invalidation checks the owner for lists and detail snapshots', () => {
    for (const key of [['project', 'p'], ['projects', 'o']]) {
      const task = { orgId: 'o', projectId: 'p' };
      expect(isTaskCompletionKey([...key, 'other'], 'a', task)).toBe(false);
      expect(isTaskCompletionKey([...key, 'a'], 'a', task)).toBe(true);
    }
  });
});
