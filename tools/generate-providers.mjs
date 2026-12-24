#!/usr/bin/env node
// The product build consumes committed outputs. Only maintainers and CI run this tool.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { delimiter, dirname, join, relative, resolve, sep } from 'node:path';
import { homedir } from 'node:os';
import { parseArgs } from 'node:util';
import { chatgptMask, navigationMask, raster, themedKnot } from './provider-marks/artwork.mjs';
import { mobileCatalog } from './provider-marks/mobile.mjs';

const { values: { check, 'cloud-web': cloud } } = parseArgs({
  options: { check: { type: 'boolean' }, 'cloud-web': { type: 'string' } },
});
const root = resolve(import.meta.dirname, '..');
const web = join(root, 'web');
const targets = [web];
if (cloud) {
  const path = resolve(cloud);
  if (!existsSync(join(path, 'features/ade/agentMarks.tsx'))) throw new Error('Expected the Cloud frontend directory');
  targets.push(path);
}
const outputs = new Map();
function emit(file, content) {
  const bytes = Buffer.from(content);
  if (outputs.has(file) && !outputs.get(file).equals(bytes)) throw new Error('Conflicting output ' + file);
  outputs.set(file, bytes);
}
const mobile = (path, content) => emit(join(root, path), content);
const publish = (path, content) => emit(join(web, path), content);
const agentFile = path => join(root, 'assets/agents', path);
const read = path => outputs.get(agentFile(path)) ?? readFileSync(agentFile(path));
const mask = chatgptMask(read('chatgpt.png'));
emit(agentFile('chatgpt-mark.svg'), mask);
const knot = themedKnot(mask);
emit(agentFile('chatgpt-light.png'), knot.light);
emit(agentFile('chatgpt-dark.png'), knot.dark);

const env = { ...process.env, PATH: process.env.PATH + delimiter + join(homedir(), '.cargo', 'bin') };
const catalog = JSON.parse(execFileSync(process.env.CARGO || 'cargo', [
  'run', '--locked', '--quiet', '--package', 'po-provider-catalog', '--example', 'provider_marks',
], { cwd: root, env }), (_, value) => typeof value === 'number' ? Number(value.toPrecision(6)) : value);

const images = new Map();
function png(file) {
  if (!images.has(file)) images.set(file, raster(file, outputs.get(join(web, 'public', file))));
  return images.get(file);
}

function copyAsset(source, extract) {
  const file = source.replace(/^agents\//, '');
  if (!/^(?:[a-z0-9_-]+\/)*[a-z0-9_-]+\.(svg|png)$/.test(file)) throw new Error('Invalid artwork ' + source);
  const url = '/icons/agents/' + file;
  publish('public' + url, read(file));
  if (!extract) return url;
  const target = url.replace(/\.(svg|png)$/, '-navigation.png');
  const pixels = navigationMask(png(url));
  images.set(target, pixels);
  publish('public' + target, pixels);
  return target;
}
for (const [id, mark] of Object.entries(catalog.marks)) {
  if (!/^[a-z][a-z0-9-]*$/.test(id) || catalog.keys[id] !== id) throw new Error('Invalid provider key ' + id);
  // Preserve existing public URLs even if the launcher now uses a template.
  for (const file of mark.artwork) copyAsset(file, false);
  delete mark.artwork;
  for (const role of [mark.brand, mark.navigation, mark.launcher]) {
    role.light = copyAsset(role.light, role.extractMask);
    role.dark = copyAsset(role.dark, role.extractMask);
    delete role.extractMask;
  }
}
for (const key of Object.keys(catalog.keys)) {
  if (!/^[a-z0-9 _.-]+$/.test(key)) throw new Error('Invalid icon alias ' + key);
}

const license = read('lobe-icons-license.txt');
publish('public/icons/agents/lobe-icons-license.txt', license);
// The pinned shared UI has stable legacy URLs. Its vendoring step owns the
// component source, while this tool owns all the artwork at those URLs.
const legacy = readFileSync(join(web, 'packages/desktop-ui/src/shared-ui/core/rendererAssetCatalog.ts'), 'utf8');
for (const [, file] of legacy.matchAll(/"assets\/icons\/agents\/([\w.-]+)"/g)) {
  publish('public/assets/icons/agents/' + file, read(file));
}
publish('public/assets/icons/agents/lobe-icons-license.txt', license);
const json = value => JSON.stringify(value, null, 2) + '\n';
publish('generated/provider-marks.json', json(catalog));
mobileCatalog(catalog, png, mobile);
mobile('mobile/android/app/src/main/res/drawable-nodpi/ic_stat_puppy.png',
  png(catalog.marks[catalog.keys.hosted].navigation.light));

const webFiles = {};
for (const [file, bytes] of outputs) {
  if (!file.startsWith(web + sep)) continue;
  const rel = relative(web, file).split(sep).join('/');
  webFiles[rel] = createHash('sha256').update(bytes).digest('hex');
}
publish('generated/provider-files.json', json(webFiles));
if (cloud) {
  for (const path of [...Object.keys(webFiles), 'generated/provider-files.json']) {
    emit(join(targets[1], path), outputs.get(join(web, path)));
  }
}

const stale = [];
function checkExtras(folder, match = () => true) {
  if (!existsSync(folder)) return;
  for (const file of readdirSync(folder, { recursive: true, withFileTypes: true })) {
    const path = join(file.parentPath, file.name);
    if (file.isFile() && file.name !== '.DS_Store' && match(relative(folder, path).split(sep).join('/')) && !outputs.has(path)) stale.push(path);
  }
}
for (const dir of targets) {
  for (const path of ['public/icons/agents', 'public/assets/icons/agents']) checkExtras(join(dir, path));
}
checkExtras(join(root, 'mobile/ios/Shared/Marks.xcassets'), p => p.startsWith('agent-'));
checkExtras(join(root, 'mobile/android/app/src/main/res'), p => /^drawable[^/]*\/(agent_|ic_stat_puppy\.)/.test(p));
if (stale.length) throw new Error('Obsolete provider files. Review and remove:\n' + stale.join('\n'));
for (const [file, bytes] of outputs) {
  if (existsSync(file) && bytes.equals(readFileSync(file))) continue;
  if (check) stale.push(file);
  else {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, bytes);
  }
}
if (stale.length) throw new Error('Run npm run generate:providers. Stale files:\n' + stale.join('\n'));
execFileSync('python3', ['tools/generate-assets-rs.py', ...(check ? ['--check'] : [])], { cwd: root, stdio: 'inherit' });
console.log(`Provider marks: ${Object.keys(catalog.marks).length} brands, ${Object.keys(catalog.keys).length} keys, ${outputs.size} verified outputs`);
