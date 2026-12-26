import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiRawRequest } from '@/lib/apiClient';
import { lastOnlineTime, personalHosts, usePersonalHosts } from '@/features/ade/store/personalHosts';

vi.mock('@/lib/apiClient', () => ({ apiRawRequest: vi.fn() }));

const registration = 'a0000000-0000-4000-8000-000000000001';
const device = 'a0000000-0000-4000-8000-000000000002';
const folder = 'a0000000-0000-4000-8000-000000000003';
const mac = {
  id: registration, registration_id: registration, device_id: device, state: 'active',
  name: 'Ding', platform: 'darwin', online: true, folders: [],
};
const read = { id: folder, name: 'Home', state: 'active', capabilities: ['folder.read'] };

describe('Web personal computer inventory', () => {
  afterEach(() => { vi.useRealTimers(); vi.resetAllMocks(); sessionStorage.clear(); });

  it('keeps a personal machine online without any grants and excludes VM mirrors and revoked registrations', () => {
    expect(personalHosts({ devices: [
      mac, { ...mac, managed_by: 'cloud' }, { ...mac, device_id: 'vm:abc' },
      { ...mac, state: 'revoked' }, { ...mac, registration_id: folder },
      { ...mac, id: 'bad' }, null,
    ] })).toEqual([{
      deviceId: device, registrationId: registration, name: 'Ding', status: 'online', platform: 'darwin', folders: [],
    }]);
    expect(personalHosts({ devices: [mac, { ...mac, id: folder, registration_id: folder }] })).toEqual([]);
    expect(() => personalHosts({})).toThrow();
  });

  it('uses Desktop presence rounding, only with a timestamp from the inventory', () => {
    const last_seen_at = '2026-12-24T09:00:00.123456+08:00';
    const seen = personalHosts({ devices: [{ ...mac, online: false, last_seen_at }] })[0].lastSeenAt!;
    expect(seen).toBe(Date.parse('2026-12-24T01:00:00.123Z'));
    expect(personalHosts({ devices: [{ ...mac, last_seen_at: '123' }] })[0].lastSeenAt).toBeUndefined();
    expect(lastOnlineTime('en', seen, seen - 60000)).toBe('now');
    expect(lastOnlineTime('en', seen, seen + 30000)).toBe('1 minute ago');
    expect(lastOnlineTime('zh', seen, seen + 60 * 60000)).toBe('1小时前');
    expect(lastOnlineTime('en', seen, seen + 47.5 * 3600000)).toBe('2 days ago');
  });

  it('honors pause even with a live route and only displays active, readable grants', () => {
    const folders = [read, { ...read, state: 'paused' }, { ...read, capabilities: ['folder.shell'] }];
    expect(personalHosts({ devices: [{ ...mac, inbound_paused: true, folders }] })[0]).toMatchObject({
      status: 'paused', folders: [{ name: 'Home', writable: false, terminal: false }],
    });
    expect(personalHosts({ devices: [{ ...mac, state: 'paused', online: false }] })[0].status).toBe('paused');
    expect(personalHosts({ devices: [{ ...mac, online: false }] })[0].status).toBe('offline');
  });

  it('only narrows grants during a rollout, including with an unfiltered inventory', () => {
    const full = { ...read, capabilities: ['folder.read', 'folder.write', 'folder.agent', 'folder.shell'] };
    const project = (keys: string[], folder = full) =>
      personalHosts({ devices: [{ ...mac, folders: [folder], client_disabled: keys }] })[0];
    expect(project(['screen.control'])).not.toHaveProperty('screenDisabled');
    expect(project(['terminal', 'screen'])).toMatchObject({
      screenDisabled: true, folders: [{ agent: true, terminal: false, writable: true }],
    });
    expect(project(['agent']).folders[0]).toMatchObject({ agent: false, terminal: true });
    expect(project(['files']).folders).toEqual([]);
    expect(project([], { ...read, capabilities: ['folder.read', 'folder.shell'] }).folders[0].terminal).toBe(false);
  });

  it('isolates account changes, clears revoked hosts on focus and stops at sign-out', async () => {
    const api = vi.mocked(apiRawRequest);
    let finish!: (value: unknown) => void;
    api.mockReturnValueOnce(new Promise(done => { finish = done; }))
      .mockResolvedValueOnce({ devices: [{ ...mac, name: 'Second' }] })
      .mockResolvedValueOnce({ devices: [] });
    const { result, rerender } = renderHook((user: string | null) => usePersonalHosts(user), { initialProps: 'a' as string | null });
    expect(api).toHaveBeenCalledWith('/api/v1/hosts', expect.objectContaining({ cache: 'no-store' }));
    rerender('b');
    expect(api.mock.calls[0][1]?.signal?.aborted).toBe(true);
    await waitFor(() => expect(result.current.hosts[0]?.name).toBe('Second'));
    await act(async () => finish({ devices: [mac] }));
    expect(result.current.hosts[0].name).toBe('Second');
    act(() => { window.dispatchEvent(new Event('focus')); });
    await waitFor(() => expect(result.current.hosts).toEqual([]));
    rerender(null);
    act(() => { window.dispatchEvent(new Event('focus')); });
    expect(api).toHaveBeenCalledTimes(3);
  });

  it('backs off after transient failures without dropping the live list, then accepts an authoritative removal', async () => {
    vi.useFakeTimers();
    const api = vi.mocked(apiRawRequest);
    api.mockResolvedValueOnce({ devices: [mac] })
      .mockRejectedValueOnce(new Error('timeout'))
      .mockRejectedValueOnce({ status: 503 })
      .mockResolvedValueOnce({ devices: [{ ...mac, online: false }] })
      .mockResolvedValueOnce({ devices: [] });
    const { result } = renderHook(() => usePersonalHosts('user'));
    const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
    await advance(0);
    const first = result.current.hosts;
    expect(first[0]?.status).toBe('online');
    await advance(30_000);
    expect(result.current.hosts).toBe(first);
    await advance(2_000);
    expect(api).toHaveBeenCalledTimes(3);
    expect(result.current.hosts).toBe(first);
    await advance(4_000);
    expect(result.current.hosts[0]?.status).toBe('offline');
    await advance(30_000);
    expect(result.current.hosts).toEqual([]);
    expect(sessionStorage.length).toBe(0);
  });

  it('restores only short-lived display metadata in the same tab and account', async () => {
    vi.useFakeTimers();
    const api = vi.mocked(apiRawRequest);
    api.mockResolvedValueOnce({ devices: [{ ...mac, folders: [read] }] })
      .mockReturnValue(new Promise(() => {}));
    const first = renderHook(() => usePersonalHosts('user'));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(first.result.current.hosts[0]?.folders).toHaveLength(1);
    first.unmount();
    expect(JSON.stringify(sessionStorage)).not.toContain(folder);
    const next = renderHook((owner: string) => usePersonalHosts(owner), { initialProps: 'user' });
    expect(next.result.current.loading).toBe(true);
    expect(next.result.current.hosts[0]).toMatchObject({ name: 'Ding', status: 'loading', folders: [] });
    next.rerender('other');
    expect(next.result.current.hosts).toEqual([]);
    vi.setSystemTime(Date.now() + 16 * 60_000);
    next.rerender('user');
    expect(next.result.current.hosts).toEqual([]);
  });

  it('does not retain capabilities or cached icons after explicit denial, and supports manual retry', async () => {
    vi.mocked(apiRawRequest).mockResolvedValueOnce({ devices: [mac] })
      .mockRejectedValueOnce({ status: 403 }).mockRejectedValueOnce({ status: 404 });
    const { result } = renderHook(() => usePersonalHosts('user'));
    await waitFor(() => expect(result.current.hosts).toHaveLength(1));
    act(result.current.refresh);
    await waitFor(() => expect(result.current.failed).toBe(true));
    expect(result.current.hosts).toEqual([]);
    expect(sessionStorage.length).toBe(0);
    act(result.current.refresh);
    await waitFor(() => expect(result.current.failed).toBe(false));
  });
});
