import { render, act } from '@testing-library/react';
import { afterEach, it, expect, vi } from 'vitest';
import { SWRConfig } from 'swr';
import { SWRGlobalProvider } from '@/app/SWRProvider';
import { WorkspaceFilesProvider } from '@/features/files/WorkspaceFilesProvider';

const { status, observe } = vi.hoisted(() => ({ status: vi.fn(), observe: vi.fn() }));
vi.mock('@/contexts/AccountProvider', () => ({ useAuth: () => ({ userId: 'u' }) }));
vi.mock('@/client/application/workspace', () => ({ observeWorkspace: observe }));
vi.mock('@/client/application/files/live', () => ({
  createWorkspaceFiles: () => ({}), publishedFiles: {}, workspaceStatus: status,
}));
vi.mock('@/lib/hooks/useWorkspaceFiles', async () => ({
  WorkspaceFilesContext: (await import('react')).createContext(null),
}));

afterEach(() => vi.useRealTimers());

async function mount(pending = false, connected = true) {
  vi.useFakeTimers();
  vi.setSystemTime(0);
  status.mockResolvedValue({ workspace: {
    id: 'w', project_id: 'p', generation: 'g', state: 'running', operation: {pending},
  } });
  let stream!: ReadableStreamDefaultController<Uint8Array>;
  observe.mockImplementation(() => connected
    ? Promise.resolve(new Response(new ReadableStream({
        start(controller) {
          stream = controller;
          controller.enqueue(new TextEncoder().encode(': keepalive\n\n'));
        },
      })))
    : new Promise(() => {}));
  render(<SWRConfig value={{provider: () => new Map()}}>
    <SWRGlobalProvider>
      <WorkspaceFilesProvider projectId="p"><div /></WorkspaceFilesProvider>
    </SWRGlobalProvider>
  </SWRConfig>);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  return stream;
}

it('polls at most twice in a stable minute and checks promptly on stream loss', async () => {
  const stream = await mount();
  for (let i = 0; i < 5; i++) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
      stream.enqueue(new TextEncoder().encode(': keepalive\n\n'));
    });
  }
  await act(async () => { await vi.advanceTimersByTimeAsync(9_999); });
  expect(status).toHaveBeenCalledTimes(2);
  await act(async () => { stream.close(); });
  expect(status).toHaveBeenCalledTimes(3);
});

it.each([[true, true], [false, false]])('preserves fast checks for pending=%s connected=%s', async (pending, connected) => {
  await mount(pending, connected);
  await act(async () => { await vi.advanceTimersByTimeAsync(12_500); });
  expect(status).toHaveBeenCalledTimes(3);
});

it('rechecks status when a connected stream stops sending heartbeats', async () => {
  await mount();
  await act(async () => { await vi.advanceTimersByTimeAsync(24_999); });
  expect(status).toHaveBeenCalledTimes(1);
  await act(async () => { await vi.advanceTimersByTimeAsync(1); });
  expect(status).toHaveBeenCalledTimes(2);
});
