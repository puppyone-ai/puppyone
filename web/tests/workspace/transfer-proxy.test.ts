// @vitest-environment node
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { transferRoute } from '@/app/api/_shared/transfer';

beforeEach(() => {
  vi.stubEnv('API_INTERNAL_URL', 'http://cloud.invalid');
});
afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

it.each(['path=../hosts', 'path=one&path=other', 'path=tasks/%3Fx', 'path=%2Fapi'])(
  'rejects an invalid proxy destination (%s)', async query => {
    const fetch = vi.fn();
    vi.stubGlobal('fetch', fetch);
    const res = await transferRoute('ingest')(new Request('http://app.invalid/api/ingest?' + query));
    expect(res.status).toBe(400);
    expect(fetch).not.toHaveBeenCalled();
  },
);

it('streams the original part, drops cookies and cancels the body upstream', async () => {
  const cancel = vi.fn();
  const response = new Response(new ReadableStream({ cancel }));
  const fetch = vi.fn().mockResolvedValue(response);
  vi.stubGlobal('fetch', fetch);
  const controller = new AbortController();
  const request = new Request('http://app.invalid/api/upload?path=part&task_id=a%26b&part_number=1', {
    method: 'PUT', body: 'part', signal: controller.signal,
    headers: { authorization: 'Bearer example', cookie: 'secret=hidden' },
  });
  const result = await transferRoute('upload')(request);
  const [url, options] = fetch.mock.calls[0];
  expect(url.href).toBe('http://cloud.invalid/api/v1/upload/part?task_id=a%26b&part_number=1');
  expect(options.body).toBe(request.body);
  expect(options.headers.get('authorization')).toBe('Bearer example');
  expect(options.headers.has('cookie')).toBe(false);
  expect(options.redirect).toBe('error');
  controller.abort();
  expect(options.signal.aborted).toBe(true);
  await expect(result.text()).rejects.toMatchObject({ name: 'AbortError' });
  expect(cancel).toHaveBeenCalledTimes(1);
});
