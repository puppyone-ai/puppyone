import { StrictMode } from 'react';
import { renderHook } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { ComputerWorkspace } from '@/features/ade/store/computerWorkspace';
import { useScopedAdeStores } from '@/features/ade/store/useScopedAdeStores';
import { createCloudProjectFiles, type CloudProjectFilesInput } from '@/features/cloud-files/cloudDataPort';

const api = vi.hoisted(() => ({ raw: vi.fn() }));
vi.mock('@/client/browser/http', () => ({ apiRawRequest: api.raw }));

beforeEach(() => {
  localStorage.clear();
  sessionStorage.clear();
});

it('does no I/O while selecting services and isolates a hosted submission identity', () => {
  const computer = new ComputerWorkspace('owner', 'p');
  const chat = computer.chat();
  expect(computer.chat()).toBe(chat);
  expect(computer.chat('agent').agentId).toBe('agent');
  expect(chat.agentId).toBe('');
  expect(computer.files(createCloudProjectFiles, 'Name', true)).toBeTruthy();
  expect(api.raw).not.toHaveBeenCalled();
  computer.dispose();
  expect(computer.signal.aborted).toBe(true);
  expect(() => computer.chat()).toThrow();
  expect(computer.files(createCloudProjectFiles, 'Name', true)).toBeNull();
});

it('reuses the drawer service in previews and revokes stale work after generation or access changes', () => {
  const computer = new ComputerWorkspace('one', 'project');
  const create = vi.fn((input: CloudProjectFilesInput) => ({
    ...createCloudProjectFiles(input), pinnedGeneration: () => 'g1',
  }));
  const first = computer.files(create, 'Name', true, 'g1');
  expect(computer.files(create, 'Name', true)).toBe(first);
  const rebuilt = computer.files(create, 'Name', true, 'g2');
  expect(first).not.toBe(rebuilt);
  expect(create.mock.calls[0][0].isCurrent?.()).toBe(false);
  const reader = computer.files(create, 'Name', false);
  expect(reader?.writable).toBe(false);
  expect(reader).not.toBe(rebuilt);
  expect(create.mock.calls[1][0].isCurrent?.()).toBe(false);
  expect(create.mock.calls[2][0].isCurrent?.()).toBe(true);
  computer.dispose();
  expect(create.mock.calls[2][0].isCurrent?.()).toBe(false);
});

it('keeps stores across route changes, retires them on account changes and tolerates StrictMode', async () => {
  const create = vi.fn(createCloudProjectFiles);
  const { result, rerender, unmount } = renderHook(
    ({ user, home }) => useScopedAdeStores(user, home ? 'home' : 'computer'),
    { initialProps: { user: 'one', home: true }, wrapper: StrictMode },
  );
  const first = result.current;
  const disposeScreen = vi.spyOn(first.screen, 'dispose');
  const files = first.pool.projectFiles('p', create, 'Name', true);
  await Promise.resolve();
  rerender({ user: 'one', home: false });
  expect(result.current).toBe(first);
  expect(first.pool.projectFiles('p', create, 'Name', true)).toBe(files);
  expect(disposeScreen).not.toHaveBeenCalled();
  rerender({ user: 'two', home: false });
  expect(disposeScreen).toHaveBeenCalledOnce();
  expect(create.mock.calls[0][0].isCurrent?.()).toBe(false);
  const second = result.current;
  expect(second.pool.projectFiles('p', create, 'Name', true)).not.toBe(files);
  expect(create.mock.calls[1][0].userId).toBe('two');
  second.library.removeMachine('p');
  expect(create.mock.calls[1][0].isCurrent?.()).toBe(false);
  expect(second.pool.projectFiles('p', create, 'Name', true)).toBeNull();
  second.pool.projectFiles('other', create, 'Other', false);
  unmount();
  await Promise.resolve();
  expect(create.mock.calls[2][0].isCurrent?.()).toBe(false);
});
