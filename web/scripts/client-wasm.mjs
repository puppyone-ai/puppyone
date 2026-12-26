import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { relative, resolve, sep } from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const command = process.argv[2];
const pkg = 'packages/client-wasm/';
const binding = process.env.WASM_BINDGEN || 'wasm-bindgen';
const manifest = resolve(root, pkg, 'manifest.json');
const standalone = !existsSync(resolve(root, '../Cargo.toml')) && !existsSync(resolve(root, '../client'));
const read = file => readFileSync(resolve(root, file));
const hash = file => {
  const path = resolve(root, file);
  const content = statSync(path).isDirectory()
    ? JSON.stringify(readdirSync(path).filter(name => !name.startsWith('.')).sort())
    : read(file);
  return createHash('sha256').update(content).digest('hex');
};
const local = ['wasm/Cargo.toml', 'wasm/Cargo.lock',
  ...readdirSync(resolve(root, 'wasm/src'), { recursive: true }).filter(file => file.endsWith('.rs')).sort().map(file => 'wasm/src/' + file),
  ...['client_core.js', 'client_core.d.ts', 'client_core_bg.wasm', 'client_core_bg.wasm.d.ts'].map(file => pkg + file)];
const artifact = 'wasm/target/wasm32-unknown-unknown/release/puppyone_web_client';

function sources() {
  // Cargo's depfile lists the actual target modules and include_str!/include_bytes!
  // inputs. Native-only GPUI or Server edits must not invalidate a browser package.
  const contents = read(artifact + '.d').toString('utf8').split(/\r?\n/)[0];
  const prerequisites = contents.slice(contents.indexOf(': ') + 2)
    .split(/(?<!\\) /).filter(Boolean).map(file => file.replaceAll('\\ ', ' '));
  const names = new Set(['../Cargo.toml', '../client/Cargo.toml', '../shared/rust/contracts/Cargo.toml', '../shared/rust/theme/Cargo.toml']);
  for (const item of prerequisites) {
    const name = relative(root, resolve(root, item)).split(sep).join('/');
    if (name.startsWith('../') && !name.startsWith('../../')) names.add(name);
  }
  if (!names.has('../client/src/lib.rs')) throw new Error('Web bindings must link po-client');
  return [...names].sort();
}

if (command === 'build') {
  if (standalone) throw new Error('Rebuilding Client WASM requires a full checkout');
  const version = execFileSync(binding, ['--version'], { encoding: 'utf8' }).trim();
  if (version !== 'wasm-bindgen 0.2.129') throw new Error('Expected wasm-bindgen 0.2.129');
  const options = { cwd: root, stdio: 'inherit' };
  const cargoHome = process.env.CARGO_HOME || resolve(homedir(), '.cargo');
  const flags = [
    '--remap-path-prefix=' + resolve(root, '..') + '=/puppyone',
    '--remap-path-prefix=' + cargoHome + '=/cargo',
  ];
  execFileSync('cargo', [
    'build', '--manifest-path', 'wasm/Cargo.toml', '--locked', '--release',
    '--target', 'wasm32-unknown-unknown', '--target-dir', 'wasm/target',
  ], { ...options, env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') } });
  execFileSync(binding, [
    '--target', 'web', '--out-dir', pkg, '--out-name', 'client_core', artifact + '.wasm',
  ], options);
  const hashes = Object.fromEntries([...local, ...sources()].map(file => [file, hash(file)]));
  writeFileSync(manifest, JSON.stringify(hashes, null, 2) + '\n');
} else if (command !== 'check') {
  throw new Error('Expected build or check');
}

const hashes = JSON.parse(readFileSync(manifest, 'utf8'));
for (const file of new Set([...local, ...Object.keys(hashes)])) {
  if (relative(resolve(root, '..'), resolve(root, file)).startsWith('..')) throw new Error('Invalid WASM manifest path');
  if (file.startsWith('../') && standalone) continue;
  if (hashes[file] !== hash(file)) throw new Error('Stale ' + file + '. Run npm run wasm:build from web/.');
}
if (!hashes['../client/src/lib.rs']) throw new Error('Missing shared client');
const bytes = read(pkg + 'client_core_bg.wasm');
if (!WebAssembly.validate(bytes)) throw new Error('Invalid WebAssembly binary');
console.log('Checked Client WASM (' + bytes.length + ' bytes, ' + (standalone ? 'web only' : 'full checkout') + ')');
