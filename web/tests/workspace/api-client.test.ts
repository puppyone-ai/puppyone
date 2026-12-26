import { afterEach, beforeEach, expect, it, vi } from 'vitest';
const auth = vi.hoisted(() => ({ getSession: vi.fn(), refreshSession: vi.fn(), onAuthStateChange: vi.fn(), signOut: vi.fn() }));
vi.mock('@supabase/ssr', () => ({ createBrowserClient: () => ({ auth }) }));
vi.mock('@puppyone/cloud-core', () => ({ REPOSITORY_TARGET_CONTRACT_HEADER: 'x-test-contract', REPOSITORY_TARGET_CONTRACT_VERSION: 'test' }));
const session = { access_token: 'test-token', expires_at: 9_999_999_999 };
beforeEach(async () => {
  vi.resetModules();
  const { readFileSync } = await import('node:fs');
  const { initSync } = await import('@/packages/client-wasm/client_core');
  initSync({ module: new Uint8Array(readFileSync('packages/client-wasm/client_core_bg.wasm')) });
  await (await import('@/client/bindings/runtime')).loadClient();
  vi.useFakeTimers();
  vi.stubEnv('NEXT_PUBLIC_SUPABASE_URL', 'https://example.invalid'); vi.stubEnv('NEXT_PUBLIC_SUPABASE_ANON_KEY', 'test');
  auth.getSession.mockResolvedValue({ data: { session } });
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.unstubAllEnvs(); });
it('includes time spent waiting for shared auth in the deadline', async () => {
  const fetch = vi.fn(); vi.stubGlobal('fetch', fetch);
  auth.getSession.mockReturnValue(new Promise(() => {}));
  const { json: apiRequest } = await import('@/client/bindings/api');
  const assertion = expect(apiRequest(['computers.list'], { timeoutMs: 100 })).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await assertion; expect(fetch).not.toHaveBeenCalled();
});
it.each(['json', 'raw'] as const)('%s keeps the timer through a stalled JSON body even with a caller signal', async method => {
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, status: 200, json: () => new Promise(() => {}) }));
  const apiRequest = (await import('@/client/bindings/api'))[method];
  const signal = new AbortController().signal;
  const assertion = expect(apiRequest(['computers.list'], { signal, timeoutMs: 100 })).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await assertion;
});

it('reads the actual workspace JSON contract through authenticated transport', async () => {
  const workspace = { id: 'w', project_id: 'p', generation: 'g', state: 'running', target_ref: 'refs/heads/main' };
  const reply = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
  const fetch = vi.fn()
    .mockResolvedValueOnce(reply({ workspace: null }))
    .mockResolvedValueOnce(reply({}, 401))
    .mockResolvedValueOnce(reply({ workspace }))
    .mockResolvedValueOnce(reply({ entries: [{ name: 'note.md', kind: 'file', size: 5, modified_ns: '1' }] }))
    .mockResolvedValueOnce(reply({ name: 'note.md', kind: 'file', content_base64: btoa('saved'), revision: 'base' }))
    .mockResolvedValueOnce(reply({ revision: 'next' }));
  vi.stubGlobal('fetch', fetch);
  auth.refreshSession.mockResolvedValue({ data: { session: { ...session, access_token: 'refreshed' } } });
  const { workspaceStatus, createWorkspaceFiles } = await import('@/lib/workspaceFiles');
  expect(await workspaceStatus('p')).toEqual({ workspace: null });
  expect(await workspaceStatus('p')).toEqual({ workspace });
  const files = createWorkspaceFiles(workspace);
  expect((await files.listDir('p')).nodes[0].path).toBe('note.md');
  expect((await files.readFile('p', 'note.md')).content_text).toBe('saved');
  expect((await files.writeFile('p', 'note.md', 'changed', 'markdown')).commit_id).toBe('');
  expect(fetch).toHaveBeenCalledTimes(6);
  expect(fetch.mock.calls[2][1].headers.Authorization).toBe('Bearer refreshed');
  expect(JSON.parse(fetch.mock.calls[5][1].body).expected_revision).toBe('base');
  expect(fetch.mock.calls.every(([url]) => url.startsWith('/api/backend/api/v1/projects/p/workbench'))).toBe(true);
});
it('401 retry shares the original deadline rather than starting another full timeout', async () => {
  const fetch = vi.fn().mockResolvedValueOnce({ status: 401, body: { cancel: vi.fn() } }); vi.stubGlobal('fetch', fetch);
  auth.refreshSession.mockImplementation(() => new Promise(resolve => setTimeout(() => resolve({ data: { session } }), 150)));
  const { json: apiRequest } = await import('@/client/bindings/api');
  const assertion = expect(apiRequest(['computers.list'], { timeoutMs: 100 })).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await assertion;
  await vi.advanceTimersByTimeAsync(100); expect(fetch).toHaveBeenCalledTimes(1);
});
it('aborting one caller does not cancel shared authentication for another caller', async () => {
  let resolve!: (value: unknown) => void;
  auth.getSession.mockReturnValue(new Promise(r => { resolve = r; }));
  const fetch = vi.fn().mockResolvedValue({ ok: true, status: 200, json: async () => ({ code: 0, data: 'ok' }) }); vi.stubGlobal('fetch', fetch);
  const { json: apiRequest } = await import('@/client/bindings/api');
  const caller = new AbortController();
  const a = apiRequest(['organizations.list'], { signal: caller.signal }); const b = apiRequest(['computers.list']);
  const assertion = expect(a).rejects.toMatchObject({ name: 'AbortError' }); caller.abort(); await assertion;
  resolve({ data: { session } }); expect(await b).toBe('ok'); expect(fetch).toHaveBeenCalledTimes(1);
});

it('refreshes authentication for an SSE request through the shared proxy', async () => {
  const stream = new Response('id: 1\nevent: text\ndata: {}\n\n', { headers: { 'Content-Type': 'text/event-stream' } });
  const fetch = vi.fn().mockResolvedValueOnce(new Response('{}', { status: 401 })).mockResolvedValueOnce(stream);
  vi.stubGlobal('fetch', fetch);
  auth.refreshSession.mockResolvedValue({ data: { session: { ...session, access_token: 'refreshed' } } });
  const { stream: apiStreamRequest } = await import('@/client/bindings/api');
  const response = await apiStreamRequest(['agent.follow', 'p1', 'run-1'], undefined, 'after=9');
  expect(await response.text()).toContain('event: text');
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(fetch.mock.calls[1][0]).toBe('/api/backend/api/v1/projects/p1/host/runs/run-1/events?after=9');
  expect(fetch.mock.calls[1][1].headers.Authorization).toBe('Bearer refreshed');
});
it('keeps the SSE deadline through the body and cancels upstream on timeout', async () => {
  const cancel = vi.fn();
  const response = new Response(new ReadableStream({ pull() { return new Promise(() => {}); }, cancel }),
    { headers: { 'Content-Type': 'text/event-stream' } });
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue(response));
  const { stream: apiStreamRequest } = await import('@/client/bindings/api');
  const result = await apiStreamRequest(['agent.follow', 'p1', 'run-1'], { timeoutMs: 100 });
  const reading = expect(result.text()).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await reading; expect(cancel).toHaveBeenCalled();
});
it('propagates caller cancellation to SSE without another stop command', async () => {
  const cancel = vi.fn();
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(new ReadableStream({ pull() { return new Promise(() => {}); }, cancel }))));
  const { stream: apiStreamRequest } = await import('@/client/bindings/api');
  const caller = new AbortController();
  const response = await apiStreamRequest(['agent.follow', 'p1', 'run-1'], { signal: caller.signal });
  const reading = expect(response.text()).rejects.toMatchObject({ name: 'AbortError' });
  caller.abort(); await reading; expect(cancel).toHaveBeenCalled();
});

it('refreshes for future operations but never silently resubmits a mutation', async () => {
  const fetch = vi.fn().mockResolvedValueOnce(new Response('{}', { status: 401 }))
    .mockResolvedValueOnce(Response.json({ code: 0, data: 'ok' }));
  vi.stubGlobal('fetch', fetch);
  auth.refreshSession.mockResolvedValue({ data: { session: { ...session, access_token: 'new' } } });
  const { json } = await import('@/client/bindings/api');
  await expect(json(['projects.create'], { body: '{}' })).rejects.toMatchObject({ status: 401 });
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(await json(['projects.list'])).toBe('ok');
  expect(fetch.mock.calls[1][1].headers.Authorization).toBe('Bearer new');
});

it('rejects unknown routes, incompatible adapters, reserved headers and traversal before fetch', async () => {
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  const { json } = await import('@/client/bindings/api');
  await expect(json(['https://other.invalid/'] as never)).rejects.toBeTruthy();
  await expect(json(['screens.rfb', 'p'])).rejects.toThrow('invalid_transport');
  await expect(json(['projects.read', '..'])).rejects.toBeTruthy();
  await expect(json(['projects.read', 'p'], { headers: { aUtHoRiZaTiOn: 'other' } }))
    .rejects.toThrow('reserved_header');
  expect(fetch).not.toHaveBeenCalled();
});

it('retiring the login aborts the old read even when a late token resolves', async () => {
  let complete!: (value: unknown) => void;
  auth.getSession.mockImplementationOnce(() => new Promise(resolve => { complete = resolve; }));
  const fetch = vi.fn().mockResolvedValueOnce(Response.json({ code: 0, data: 'ok' }));
  vi.stubGlobal('fetch', fetch);
  const { json } = await import('@/client/bindings/api');
  const old = expect(json(['computers.list'])).rejects.toMatchObject({ name: 'AbortError' });
  const notify = auth.onAuthStateChange.mock.calls.at(-1)![0];
  notify('SIGNED_OUT', null);
  notify('SIGNED_IN', { ...session, user: { id: 'new' }, access_token: 'owner2' });
  complete({ data: { session } });
  await old;
  expect(await json(['computers.list'])).toBe('ok');
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(fetch.mock.calls[0][1].headers.Authorization).toBe('Bearer owner2');
});

it('drops queued SSE data on a login switch even if the consumer paused', async () => {
  const cancel = vi.fn();
  const source = new ReadableStream({
    start(controller) { controller.enqueue(new Uint8Array([1])); },
    cancel,
  });
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(source)));
  const { stream } = await import('@/client/bindings/api');
  const response = await stream(['agent.follow', 'p', 'run']);
  const notify = auth.onAuthStateChange.mock.calls.at(-1)![0];
  notify('SIGNED_OUT', null);
  expect(cancel).toHaveBeenCalledTimes(1);
  await expect(response.text()).rejects.toMatchObject({ name: 'AbortError' });
});

it('uses the admitted project for byte reads and native media tickets', async () => {
  const fetch = vi.fn().mockResolvedValueOnce(new Response('file'));
  vi.stubGlobal('fetch', fetch);
  const { publishedBytes, signedResource } = await import('@/client/bindings/api');
  const data = await publishedBytes('p', new URLSearchParams({ path: 'a & b' }));
  expect(await data.text()).toBe('file');
  expect(fetch.mock.calls[0][0]).toBe('/api/backend/api/v1/content/p/raw?path=a+%26+b');
  const path = '/api/v1/content/p/inline?token=t';
  expect(signedResource('p', 'inline', path)).toBe('/api/backend' + path);
  for (const invalid of ['//example.invalid' + path, path.replace('/p/', '/q/'), path.replace('inline', 'download')]) {
    expect(() => signedResource('p', 'inline', invalid)).toThrow('invalid_signed_resource');
  }
});
