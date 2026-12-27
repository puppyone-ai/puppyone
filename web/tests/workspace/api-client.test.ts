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
  const { json: apiRequest } = await import('@/client/cloud_access/api');
  const assertion = expect(apiRequest(['computers.list'], { timeoutMs: 100 })).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await assertion; expect(fetch).not.toHaveBeenCalled();
});
it.each(['json', 'raw'] as const)('%s keeps the timer through a stalled JSON body even with a caller signal', async method => {
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, status: 200, json: () => new Promise(() => {}) }));
  const apiRequest = (await import('@/client/cloud_access/api'))[method];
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
  const { workspaceStatus, createWorkspaceFiles } = await import('@/client/application/files/live');
  expect(await workspaceStatus('p')).toEqual({ workspace: null });
  expect(await workspaceStatus('p')).toEqual({ workspace });
  expect(fetch.mock.calls[0][0]).toContain('workbench?status_only=true');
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
  const { json: apiRequest } = await import('@/client/cloud_access/api');
  const assertion = expect(apiRequest(['computers.list'], { timeoutMs: 100 })).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await assertion;
  await vi.advanceTimersByTimeAsync(100); expect(fetch).toHaveBeenCalledTimes(1);
});
it('aborting one caller does not cancel shared authentication for another caller', async () => {
  let resolve!: (value: unknown) => void;
  auth.getSession.mockReturnValue(new Promise(r => { resolve = r; }));
  const fetch = vi.fn().mockResolvedValue({ ok: true, status: 200, json: async () => ({ code: 0, data: 'ok' }) }); vi.stubGlobal('fetch', fetch);
  const { json: apiRequest } = await import('@/client/cloud_access/api');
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
  const { stream: apiStreamRequest } = await import('@/client/server_access/api');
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
  const { stream: apiStreamRequest } = await import('@/client/server_access/api');
  const result = await apiStreamRequest(['agent.follow', 'p1', 'run-1'], { timeoutMs: 100 });
  const reading = expect(result.text()).rejects.toMatchObject({ name: 'TimeoutError' });
  await vi.advanceTimersByTimeAsync(100); await reading; expect(cancel).toHaveBeenCalled();
});
it('propagates caller cancellation to SSE without another stop command', async () => {
  const cancel = vi.fn();
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(new ReadableStream({ pull() { return new Promise(() => {}); }, cancel }))));
  const { stream: apiStreamRequest } = await import('@/client/server_access/api');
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
  const { json } = await import('@/client/cloud_access/api');
  await expect(json(['projects.create'], { body: '{}' })).rejects.toMatchObject({ status: 401 });
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(await json(['projects.list'])).toBe('ok');
  expect(fetch.mock.calls[1][1].headers.Authorization).toBe('Bearer new');
});

it('rejects unknown routes, incompatible adapters, reserved headers and traversal before fetch', async () => {
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  const { json } = await import('@/client/cloud_access/api');
  await expect(json(['https://other.invalid/'] as never)).rejects.toBeTruthy();
  await expect(json(['screens.rfb', 'p'] as never)).rejects.toThrow('wrong_service');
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
  const { json } = await import('@/client/cloud_access/api');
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
  const { stream } = await import('@/client/server_access/api');
  const response = await stream(['agent.follow', 'p', 'run']);
  const notify = auth.onAuthStateChange.mock.calls.at(-1)![0];
  notify('SIGNED_OUT', null);
  expect(cancel).toHaveBeenCalledTimes(1);
  await expect(response.text()).rejects.toMatchObject({ name: 'AbortError' });
});

it('uses the admitted project for byte reads and native media tickets', async () => {
  const fetch = vi.fn().mockResolvedValueOnce(new Response('file'));
  vi.stubGlobal('fetch', fetch);
  const { publishedBytes, signedResource } = await import('@/client/cloud_access/api');
  const data = await publishedBytes('p', new URLSearchParams({ path: 'a & b' }));
  expect(await data.text()).toBe('file');
  expect(fetch.mock.calls[0][0]).toBe('/api/backend/api/v1/content/p/raw?path=a+%26+b');
  const path = '/api/v1/content/p/inline?token=t';
  expect(signedResource('p', 'inline', path)).toBe('/api/backend' + path);
  for (const invalid of ['//example.invalid' + path, path.replace('/p/', '/q/'), path.replace('inline', 'download')]) {
    expect(() => signedResource('p', 'inline', invalid)).toThrow('invalid_signed_resource');
  }
});

it('keeps the upload proxy path fixed and escapes task identifiers', async () => {
  const fetch = vi.fn().mockResolvedValueOnce(Response.json({ status: 'done' }));
  vi.stubGlobal('fetch', fetch);
  const { getETLTaskStatus } = await import('@/client/application/imports/tasks');
  await getETLTaskStatus('one&two');
  expect(fetch.mock.calls[0][0]).toBe('/api/ingest?path=tasks/one%26two&source_type=file');
  const { transfer } = await import('@/client/bindings/transfers');
  await expect(transfer(['etl.health'], {}, 'p%61th=other')).rejects.toBeTruthy();
  expect(fetch).toHaveBeenCalledTimes(1);
});

it('does not send an account token when accepting a connector callback', async () => {
  const fetch = vi.fn().mockResolvedValueOnce(Response.json({ data: { success: true } }));
  vi.stubGlobal('fetch', fetch);
  const { oauth } = await import('@/client/application/imports/oauth');
  expect(await oauth.notion.callback('code')).toEqual({ success: true });
  const [url, options] = fetch.mock.calls[0];
  expect(url).toBe('/api/backend/api/v1/oauth/notion/callback');
  expect(options.headers.Authorization).toBeUndefined();
  expect(options.credentials).toBe('omit');
});

class PartRequest {
  static sent: PartRequest[] = [];
  open = vi.fn();
  setRequestHeader = vi.fn();
  upload = { onprogress: vi.fn() };
  onload = vi.fn();
  onabort = vi.fn();
  status = 200;
  responseText = '{"etag":"ok"}';
  abort = vi.fn(() => this.onabort());
  send() { PartRequest.sent.push(this); }
}
const file = new File(['abcd'], 'a.txt');
const partInit = { task_id: 'file&one', filename: file.name, total_parts: 2, chunk_size: 2, s3_key: 'key', upload_id: 'u' };

it('tracks actual progress and assembles out-of-order part completions under one owner', async () => {
  PartRequest.sent = [];
  vi.stubGlobal('XMLHttpRequest', PartRequest);
  const { uploadParts } = await import('@/client/application/imports/uploads');
  const progress = vi.fn();
  const result = uploadParts(file, partInit, { onProgress: progress });
  await vi.advanceTimersByTimeAsync(0);
  const [first, second] = PartRequest.sent;
  expect(first.open).toHaveBeenCalledWith('PUT', '/api/upload?path=part&task_id=file%26one&part_number=1', true);
  expect(first.setRequestHeader).toHaveBeenCalledWith('Authorization', 'Bearer test-token');
  first.upload.onprogress({ lengthComputable: true, loaded: 1 });
  expect(progress).toHaveBeenLastCalledWith(1, 4, 25);
  second.onload();
  first.onload();
  expect(await result).toEqual([{ part_number: 1, etag: 'ok' }, { part_number: 2, etag: 'ok' }]);
  expect(progress).toHaveBeenLastCalledWith(4, 4, 100);
});

it('aborts multipart workers at logout without sending task ids through the next account', async () => {
  PartRequest.sent = [];
  vi.stubGlobal('XMLHttpRequest', PartRequest);
  const fetch = vi.fn().mockResolvedValueOnce(Response.json({ files: [partInit] }));
  vi.stubGlobal('fetch', fetch);
  const { uploadFiles } = await import('@/client/application/imports/uploads');
  const result = uploadFiles({ projectId: 'p', files: [file], parentPath: null });
  const assertion = expect(result).rejects.toMatchObject({ name: 'AbortError' });
  await vi.advanceTimersByTimeAsync(0);
  expect(PartRequest.sent).toHaveLength(2);
  auth.onAuthStateChange.mock.calls.at(-1)![0]('SIGNED_OUT', null);
  await assertion;
  for (const part of PartRequest.sent) expect(part.abort).toHaveBeenCalledOnce();
  expect(fetch).toHaveBeenCalledTimes(1);
});

it('finalizes exactly once and returns mixed upload outcomes in original file order', async () => {
  const tasks = ['a', 'b'].map(name => ({
    ...partInit, filename: name, task_id: name, total_parts: 0, upload_id: '',
  }));
  const fetch = vi.fn().mockResolvedValueOnce(Response.json({ files: tasks }))
    .mockResolvedValueOnce(Response.json({ items: [
      { task_id: 'b', status: 'failed', error: 'rejected' }, { task_id: 'a', status: 'completed' },
    ] }));
  vi.stubGlobal('fetch', fetch);
  const { uploadFiles } = await import('@/client/application/imports/uploads');
  const files = tasks.map(({ filename }) => new File([], filename));
  const results = await uploadFiles({ projectId: 'p', files, parentPath: null });
  expect(results.map(({ filename, status }) => [filename, status])).toEqual([['a', 'completed'], ['b', 'failed']]);
  expect(fetch.mock.calls.map(([url]) => url)).toEqual(['/api/upload?path=init', '/api/upload?path=complete-batch']);
});

it('does not replay device proofs or log out an unrelated valid account after a proof rejection', async () => {
  const fetch = vi.fn().mockResolvedValue(Response.json({ detail: { code: 'bad_device' } }, { status: 401 }));
  vi.stubGlobal('fetch', fetch);
  const { deviceProof } = await import('@/client/cloud_access/api');
  auth.getSession.mockResolvedValue({ data: { session: { ...session, user: { id: 'owner' } } } });
  auth.signOut.mockClear();
  auth.refreshSession.mockClear();
  const request = { signal: new AbortController().signal, body: { public_key: 'public' } };
  await expect(deviceProof(['computers.certificate', 'r'], 'owner', request)).rejects.toThrow('bad_device');
  await expect(deviceProof(['computers.enroll'], 'someone-else', request)).rejects.toMatchObject({ name: 'AbortError' });
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(fetch.mock.calls[0][0]).toBe('/api/backend/api/v1/hosts/devices/r/ssh-certificate');
  expect(auth.signOut).not.toHaveBeenCalled();
  expect(auth.refreshSession).not.toHaveBeenCalled();
});

it('opens only the admitted signed relay and closes it with the originating login', async () => {
  const close = vi.fn();
  const make = vi.fn();
  vi.stubGlobal('WebSocket', class {
    close = close;
    addEventListener = vi.fn();
    constructor(url: string, protocols: string[]) { make(url, protocols); }
  });
  auth.getSession.mockResolvedValue({ data: { session: { ...session, user: { id: 'owner' } } } });
  const { openRelay } = await import('@/client/bindings/realtime');
  const { retireLogin } = await import('@/client/bindings/loginLease');
  const request = { owner: 'owner', proof: 'po.example' };
  await openRelay(['screens.personal', 'target'], request, new AbortController().signal);
  const [url, protocols] = make.mock.calls[0];
  expect(new URL(url).pathname).toBe('/api/host-socket/screen/target');
  expect(url).not.toContain('test-token');
  expect(protocols).toEqual(['version.v1', 'version.bearer.test-token', 'po.example']);
  retireLogin();
  expect(close).toHaveBeenCalledOnce();
});
