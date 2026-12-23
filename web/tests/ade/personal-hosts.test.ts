import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiRawRequest } from '@/lib/apiClient';
import { personalHosts, usePersonalHosts } from '@/features/ade/store/personalHosts';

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
  afterEach(() => { vi.resetAllMocks(); });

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

  it('honors pause even with a live route and only displays active, readable grants', () => {
    const folders = [read, { ...read, state: 'paused' }, { ...read, capabilities: ['folder.shell'] }];
    expect(personalHosts({ devices: [{ ...mac, inbound_paused: true, folders }] })[0]).toMatchObject({
      status: 'paused', folders: [{ name: 'Home', writable: false, terminal: false }],
    });
    expect(personalHosts({ devices: [{ ...mac, state: 'paused', online: false }] })[0].status).toBe('paused');
    expect(personalHosts({ devices: [{ ...mac, online: false }] })[0].status).toBe('offline');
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

  it('does not retain old capabilities after a failed refresh, and supports manual retry', async () => {
    vi.mocked(apiRawRequest).mockResolvedValueOnce({ devices: [mac] })
      .mockRejectedValueOnce({ status: 403 }).mockRejectedValueOnce({ status: 404 });
    const { result } = renderHook(() => usePersonalHosts('user'));
    await waitFor(() => expect(result.current.hosts).toHaveLength(1));
    act(result.current.refresh);
    await waitFor(() => expect(result.current.failed).toBe(true));
    expect(result.current.hosts).toEqual([]);
    act(result.current.refresh);
    await waitFor(() => expect(result.current.failed).toBe(false));
  });
});
