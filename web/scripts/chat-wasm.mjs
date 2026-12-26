import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const command = process.argv[2];
const shared = '../shared/rust/contracts/src/agent/contract/chat_replay.rs';
const pkg = 'packages/chat-wasm/';
const binding = process.env.WASM_BINDGEN || 'wasm-bindgen';
const manifest = resolve(root, pkg, 'manifest.json');
const inputs = [shared, 'wasm/Cargo.toml', 'wasm/Cargo.lock', 'wasm/src/lib.rs'];
const outputs = ['chat_core.js', 'chat_core.d.ts', 'chat_core_bg.wasm', 'chat_core_bg.wasm.d.ts'].map(name => pkg + name);
const read = file => readFileSync(resolve(root, file));
const hash = file => createHash('sha256').update(read(file)).digest('hex');
const files = [...inputs, ...outputs];

if (command === 'build') {
  const version = execFileSync(binding, ['--version'], { encoding: 'utf8' }).trim();
  if (version !== 'wasm-bindgen 0.2.129') throw new Error('Expected wasm-bindgen 0.2.129');
  const options = { cwd: root, stdio: 'inherit' };
  execFileSync('cargo', [
    'build', '--manifest-path', 'wasm/Cargo.toml', '--locked', '--release',
    '--target', 'wasm32-unknown-unknown', '--target-dir', 'wasm/target',
  ], options);
  execFileSync(binding, [
    '--target', 'web', '--out-dir', pkg, '--out-name', 'chat_core',
    'wasm/target/wasm32-unknown-unknown/release/puppyone_web_chat.wasm',
  ], options);
  const hashes = Object.fromEntries(files.map(file => [file, hash(file)]));
  writeFileSync(manifest, JSON.stringify(hashes, null, 2) + '\n');
} else if (command !== 'check') {
  throw new Error('Expected build or check');
}

// Docker builds have only web/. A full checkout must also verify the shared Rust source.
const hashes = JSON.parse(readFileSync(manifest, 'utf8'));
const standalone = !existsSync(resolve(root, '../Cargo.toml')) && !existsSync(resolve(root, shared));
for (const file of files) {
  if (file === shared && standalone) continue;
  if (hashes[file] !== hash(file)) throw new Error('Stale ' + file + '. Run npm run wasm:build from web/.');
}
const bytes = read(pkg + 'chat_core_bg.wasm');
if (!WebAssembly.validate(bytes)) throw new Error('Invalid WebAssembly binary');
console.log('Checked chat WASM (' + bytes.length + ' bytes, ' + (standalone ? 'web only' : 'full checkout') + ')');
