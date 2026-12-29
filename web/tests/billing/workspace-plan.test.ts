import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiRawRequest } from '@/client/browser/http';
import { observeLogin, retireLogin } from '@/client/bindings/loginLease';
import { readWorkspacePlan } from '@/client/application/projects/plan';
import { billing_overview, plan_operation } from '@/packages/client-wasm/client_core';

vi.mock('@/client/browser/http', () => ({ apiRawRequest: vi.fn() }));

const owner = { org_id: 'me', user_id: 'alice', role: 'owner', can_manage_billing: true };
const summary = { org_id: 'me', plan_id: 'free', status: 'free', seat_quantity: 1 };
const allowance = {
  granted_units: 300, consumed_units: 240, reserved_units: 24, unit_seconds: 60, resets_at: '2027-01-01T00:00:00Z',
};
const usage = { runtime: { org_id: 'me', allowance } };
const catalog = {
  schema_version: '1.2', runtime: { unit_seconds: 60 }, add_ons: [],
  plans: [
    { id: 'free', name: 'Free', currency: 'USD', price_per_seat_cents: 0, seats: { minimum: 1, maximum: 1 },
      fixed_limits: { 'projects.max': 1, 'storage.max_bytes': 1e9, 'upload.max_single_file_bytes': 1e8 },
      runtime: { fixed_units: 300 } },
    { id: 'team_v2', name: 'Pro', currency: 'USD', price_per_seat_cents: 2000, public: true, purchasable: true,
      seats: { minimum: 1, maximum: 1 }, fixed_limits: { 'upload.max_single_file_bytes': 1e9 },
      per_seat_limits: { 'projects.max': 5, 'storage.max_bytes': 1e10 }, runtime: { units_per_seat: 2400 } },
    { id: 'enterprise_v2', name: 'Team', currency: 'USD', price_per_seat_cents: 4000, public: true, purchasable: true,
      seats: { minimum: 1 }, fixed_limits: { 'upload.max_single_file_bytes': 1e9 },
      per_seat_limits: { 'projects.max': 20, 'storage.max_bytes': 2e10 }, runtime: { units_per_seat: 6000 } },
  ],
};

const request = vi.mocked(apiRawRequest);
const read = () => readWorkspacePlan('alice', 'me', new AbortController().signal);

describe('Workspace plan in the signed-in Web client', () => {
  beforeEach(() => {
    observeLogin('alice');
    request.mockReset();
  });
  afterEach(() => retireLogin());

  it('checks the owner before reading the same catalog and allowance as Desktop through the real bindings', async () => {
    request.mockResolvedValueOnce({ code: 0, data: owner }).mockResolvedValueOnce(summary)
      .mockResolvedValueOnce(usage).mockResolvedValueOnce(catalog);
    expect(await read()).toEqual({
      plan: 'free', paymentFailed: false, hours: { remaining: 0.6, total: 5, reset: allowance.resets_at },
      offer: { cents: 2000, currency: 'USD', hours: 40 },
    });
    expect(request.mock.calls.map(([path]) => path)).toEqual([
      '/api/v1/organizations/me/access', '/api/v1/billing/organizations/me/summary',
      '/api/v1/billing/organizations/me/usage', '/api/v1/billing/catalog',
    ]);
    for (const [, options] of request.mock.calls) {
      expect(options?.method ?? 'GET').toBe('GET');
      expect(options?.cache).toBe('no-store');
    }
    expect(() => plan_operation('billing.checkout', '["me"]', '')).toThrow();
  });

  it.each([
    { ...owner, role: 'viewer', can_manage_billing: false },
    { ...owner, user_id: 'bob' }, { ...owner, org_id: 'elsewhere' },
    { ...owner, role: 'member' }, { ...owner, can_manage_billing: false },
  ])('stops at access for an unverified owner %o', async access => {
    request.mockResolvedValueOnce(access);
    expect(await read()).toBeNull();
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('rejects a late access response from a previous login even for the same user', async () => {
    request.mockImplementationOnce(async () => {
      retireLogin();
      observeLogin('alice');
      return owner;
    });
    await expect(read()).rejects.toMatchObject({ name: 'AbortError' });
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('keeps a real balance without offering a stale price during an outage', async () => {
    request.mockResolvedValueOnce(owner).mockResolvedValueOnce(summary)
      .mockResolvedValueOnce(usage).mockRejectedValueOnce(new Error('offline'));
    expect(await read()).toMatchObject({ offer: null, hours: { remaining: 0.6 } });
  });

  it('drops mixed workspace data and exposes a renewal failure without offering an upgrade', () => {
    const pastDue = JSON.stringify({ ...summary, plan_id: 'enterprise_v2', status: 'past_due' });
    const wrong = JSON.stringify({ runtime: { org_id: 'another', allowance } });
    expect(billing_overview('another', pastDue, wrong, '')).toBeUndefined();
    expect(JSON.parse(billing_overview('me', pastDue, wrong, JSON.stringify(catalog))!))
      .toEqual({ paymentFailed: true, plan: 'team', offer: null, hours: null });
  });
});
