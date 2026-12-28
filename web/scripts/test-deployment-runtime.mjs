// Exercise the actual traced Next server without a Cloud account or network service.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const root = resolve(process.argv[2] || '.next/standalone');
const wasm = 'packages/client-wasm/client_core_bg.wasm';
assert.deepEqual(await readFile(resolve(root, wasm)), await readFile(wasm), 'Missing or stale server Client WASM');

async function listen(server) {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server.address().port;
}

const flags = { cloudComputers: false, personalComputers: true, screenRelay: false, billing: false, inference: 'native' };
let status = 200;
let latency = 0;
const backend = createServer(async (request, response) => {
  assert.equal(request.url, '/.well-known/puppyone');
  assert.equal(request.headers.authorization, undefined);
  assert.equal(request.headers.cookie, undefined);
  if (latency) await delay(latency);
  response.writeHead(status, { 'Content-Type': 'application/json' });
  response.end(JSON.stringify({ schemaVersion: 1, capabilities: { ...flags, extra: 'private' } }));
});

const reserved = createServer();
const port = await listen(reserved);
await new Promise(done => reserved.close(done));
const api = 'http://127.0.0.1:' + await listen(backend);
const server = spawn(process.execPath, ['server.js'], {
  cwd: root, stdio: 'inherit', env: {
    ...process.env, API_INTERNAL_URL: api, HOSTNAME: '127.0.0.1', PORT: String(port),
  },
});
const endpoint = 'http://127.0.0.1:' + port + '/api/deployment';
async function probe() {
  for (let attempt = 0; attempt < 100 && server.exitCode === null; attempt++) {
    try {
      return await fetch(endpoint, { signal: AbortSignal.timeout(12_000), headers: { Cookie: 'test=1' } });
    } catch (error) {
      if (error.cause?.code !== 'ECONNREFUSED') throw error;
      await delay(100);
    }
  }
  throw new Error('Standalone deployment endpoint did not start');
}

try {
  const published = await probe();
  assert.equal(published.status, 200);
  assert.deepEqual(await published.json(), {
    schemaVersion: 1, source: 'published', directories: 'personal', refreshAfterMs: 300_000,
    capabilities: { ...flags, cloudScreen: false, isolatedAgents: false },
  });
  for (const code of [401, 403, 410]) {
    status = code;
    const denied = await probe();
    assert.equal(denied.status, 403);
    const snapshot = await denied.json();
    assert.equal(snapshot.source, 'denied');
    assert.equal(snapshot.refreshAfterMs, 60_000);
    assert.equal(snapshot.directories, 'disabled');
    assert.equal(snapshot.capabilities.personalComputers, false);
    assert.equal(snapshot.capabilities.cloudComputers, false);
  }
  status = 404;
  assert.equal((await probe()).status, 503, 'A local deployment cannot inherit hosted capabilities');
  status = 200;
  // A healthy service may consistently take longer than the first paint budget.
  latency = 3450;
  flags.personalComputers = false;
  const recovered = await probe();
  assert.equal(recovered.status, 200, 'A slow but healthy service must be reachable on retry');
  assert.equal((await recovered.json()).directories, 'disabled');
  console.log('Standalone deployment discovery, isolation and recovery passed.');
} finally {
  if (server.exitCode === null && server.signalCode === null) {
    const done = once(server, 'exit');
    server.kill();
    await done;
  }
  backend.close();
}
