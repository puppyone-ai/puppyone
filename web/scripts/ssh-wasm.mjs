import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const command = process.argv[2];
const pkg = 'packages/ssh-wasm';
const binding = process.env.WASM_BINDGEN || 'wasm-bindgen';
const manifest = resolve(root, pkg, 'manifest.json');
const files = ['ssh-wasm/Cargo.toml', 'ssh-wasm/Cargo.lock', 'ssh-wasm/src/lib.rs',
  ...['ssh_core.js', 'ssh_core.d.ts', 'ssh_core_bg.wasm', 'ssh_core_bg.wasm.d.ts'].map(name => pkg + '/' + name)];
const read = file => readFileSync(resolve(root, file));
const vendor = '../vendor/russh/';
const standalone = !existsSync(resolve(root, '../Cargo.toml')) && !existsSync(resolve(root, vendor));

function hashes() {
  const result = Object.fromEntries(files.map(file => [file, createHash('sha256').update(read(file)).digest('hex')]));
  if (!standalone) {
    const digest = createHash('sha256');
    const sources = readdirSync(resolve(root, vendor + 'src'), { recursive: true })
      .filter(name => name.endsWith('.rs'))
      .map(name => 'src/' + name.replaceAll('\\', '/')).sort();
    for (const name of ['Cargo.toml', ...sources]) digest.update(name).update(read(vendor + name));
    result.russh = digest.digest('hex');
  }
  return result;
}

if (command === 'build') {
  if (standalone) throw new Error('Rebuilding SSH WASM requires the full checkout');
  const version = execFileSync(binding, ['--version'], { encoding: 'utf8' }).trim();
  if (version !== 'wasm-bindgen 0.2.129') throw new Error('Expected wasm-bindgen 0.2.129');
  const options = { cwd: root, stdio: 'inherit' };
  execFileSync('cargo', [
    'build', '--manifest-path', 'ssh-wasm/Cargo.toml', '--locked', '--release', '--target', 'wasm32-unknown-unknown',
  ], options);
  execFileSync(binding, [
    '--target', 'web', '--out-dir', pkg, '--out-name', 'ssh_core',
    'ssh-wasm/target/wasm32-unknown-unknown/release/puppyone_web_ssh.wasm',
  ], options);
  writeFileSync(manifest, JSON.stringify(hashes(), null, 2) + '\n');
} else if (command !== 'check') {
  throw new Error('Expected build or check');
}

const expected = JSON.parse(readFileSync(manifest, 'utf8'));
for (const [file, hash] of Object.entries(hashes())) {
  if (expected[file] !== hash) throw new Error('Stale ' + file + '. Run npm run ssh-wasm:build from web/.');
}
const bytes = read(pkg + '/ssh_core_bg.wasm');
if (!WebAssembly.validate(bytes)) throw new Error('Invalid SSH WebAssembly binary');
console.log('Checked SSH WASM (' + bytes.length + ' bytes)');
