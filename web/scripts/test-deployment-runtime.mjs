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
const backend = createServer((request, response) => {
  assert.equal(request.url, '/.well-known/puppyone');
  assert.equal(request.headers.authorization, undefined);
  assert.equal(request.headers.cookie, undefined);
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
      return await fetch(endpoint, { signal: AbortSignal.timeout(5000), headers: { Cookie: 'test=1' } });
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
    schemaVersion: 1, source: 'published', directories: 'personal',
    capabilities: { ...flags, cloudScreen: false, isolatedAgents: false },
  });
  status = 404;
  assert.equal((await probe()).status, 503, 'A local deployment cannot inherit hosted capabilities');
  status = 200;
  flags.personalComputers = false;
  assert.equal((await (await probe()).json()).directories, 'disabled');
  console.log('Standalone deployment discovery, isolation and recovery passed.');
} finally {
  if (server.exitCode === null && server.signalCode === null) {
    const done = once(server, 'exit');
    server.kill();
    await done;
  }
  backend.close();
}
