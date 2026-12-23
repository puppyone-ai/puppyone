import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const command = process.argv[2];
const pkg = 'packages/host-wasm';
const binding = process.env.WASM_BINDGEN || 'wasm-bindgen';
const manifest = resolve(root, pkg, 'manifest.json');
const files = ['host-wasm/Cargo.toml', 'host-wasm/Cargo.lock', 'host-wasm/src/lib.rs',
  ...['host_core.js', 'host_core.d.ts', 'host_core_bg.wasm', 'host_core_bg.wasm.d.ts'].map(name => pkg + '/' + name)];
const read = file => readFileSync(resolve(root, file));
const vendor = '../vendor/russh/';
const standalone = !existsSync(resolve(root, '../Cargo.toml')) && !existsSync(resolve(root, vendor));

function hashes() {
  const result = Object.fromEntries(files.map(file => [file, createHash('sha256').update(read(file)).digest('hex')]));
  if (!standalone) {
    const digest = createHash('sha256');
    const sources = readdirSync(resolve(root, vendor + 'src'), { recursive: true })
      .filter(name => name.endsWith('.rs')).sort().map(name => 'src/' + name);
    for (const name of ['Cargo.toml', ...sources]) digest.update(name).update(read(vendor + name));
    result.russh = digest.digest('hex');
  }
  return result;
}

if (command === 'build') {
  if (standalone) throw new Error('Rebuilding Host WASM requires the full checkout');
  const version = execFileSync(binding, ['--version'], { encoding: 'utf8' }).trim();
  if (version !== 'wasm-bindgen 0.2.129') throw new Error('Expected wasm-bindgen 0.2.129');
  const options = { cwd: root, stdio: 'inherit' };
  execFileSync('cargo', [
    'build', '--manifest-path', 'host-wasm/Cargo.toml', '--locked', '--release', '--target', 'wasm32-unknown-unknown',
  ], options);
  execFileSync(binding, [
    '--target', 'web', '--out-dir', pkg, '--out-name', 'host_core',
    'host-wasm/target/wasm32-unknown-unknown/release/puppyone_web_host.wasm',
  ], options);
  writeFileSync(manifest, JSON.stringify(hashes(), null, 2) + '\n');
} else if (command !== 'check') {
  throw new Error('Expected build or check');
}

const expected = JSON.parse(readFileSync(manifest, 'utf8'));
for (const [file, hash] of Object.entries(hashes())) {
  if (expected[file] !== hash) throw new Error('Stale ' + file + '. Run npm run host-wasm:build from web/.');
}
const bytes = read(pkg + '/host_core_bg.wasm');
if (!WebAssembly.validate(bytes)) throw new Error('Invalid Host WebAssembly binary');
console.log('Checked Host WASM (' + bytes.length + ' bytes)');
