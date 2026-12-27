import { render, waitFor } from '@testing-library/react';
import { SWRConfig } from 'swr';
import { expect, it, vi } from 'vitest';
import { snoozeUntil } from '@/lib/needsActionSnooze';
import { listKinds, NeedsActionSection } from '@/features/history/components/NeedsActionSection';

const history = vi.hoisted(() => vi.fn());
vi.mock('@/client/application/repository/published', () => ({ getProjectHistory: history }));

it('reads published history alone and immediately drops the old project’s alerts', async () => {
  expect(listKinds().map(kind => kind.kind)).toEqual(['risky-delete']);
  const changes = Array.from({ length: 10 }, (_, i) => ({ path: String(i), op: 'deleted' }));
  history.mockResolvedValueOnce({ commits: [{ commit_id: 'deleted-files', changes, who: 'alice' }] });
  const cache = new Map();
  const section = (projectId: string) => (
    <SWRConfig value={{ provider: () => cache }}>
      <NeedsActionSection projectId={projectId} selected={null} onSelect={vi.fn()} onItemRemoved={vi.fn()} />
    </SWRConfig>
  );
  const view = render(section('a'));
  await waitFor(() => expect(view.getByText('10 files deleted')).toBeTruthy());
  expect(history).toHaveBeenCalledExactlyOnceWith('a', 50);
  history.mockReturnValueOnce(new Promise(() => {}));
  view.rerender(section('b'));
  expect(view.queryByText('10 files deleted')).toBeNull();
  await waitFor(() => expect(history).toHaveBeenLastCalledWith('b', 50));
});

it('clears an acknowledged mass deletion without another Cloud request', async () => {
  const item = {
    kind: 'risky-delete' as const, id: 'acknowledged', scope_path: '', source: {
      commit_id: 'acknowledged', deleted_count: 11, deleted_paths: [], message: '', root_hash: '', who: 'alice',
    },
  };
  const seed = { 'risky-delete': [item] };
  const key = { projectId: 'ack', kind: item.kind, id: item.id };
  const section = (selected: boolean) => (
    <NeedsActionSection projectId={key.projectId} seedItemsByKind={seed}
      selected={selected ? { kind: item.kind, itemId: item.id } : null}
      onSelect={vi.fn()} onItemRemoved={vi.fn()} />
  );
  const view = render(section(true));
  await waitFor(() => expect(view.getByText('11 files deleted')).toBeTruthy());
  snoozeUntil(key);
  view.rerender(section(false));
  await waitFor(() => expect(view.queryByText('11 files deleted')).toBeNull());
});
