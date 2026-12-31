#!/usr/bin/env node
// All product marks come from the same SVG, including the offline first-run scene.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { Resvg, initWasm } from '@resvg/resvg-wasm';

process.chdir(fileURLToPath(new URL('..', import.meta.url)));
const { values: { check } } = parseArgs({ options: { check: { type: 'boolean' } } });
await initWasm(readFileSync(new URL(import.meta.resolve('@resvg/resvg-wasm/index_bg.wasm'))));
const source = readFileSync('assets/brand/puppy-lite.svg');
const svg = source.toString();
const [tile, one] = [...svg.matchAll(/<path d="([^"]+)" fill="[^"]+"/g)].map(m => m[1]);
if (!one || !svg.includes('viewBox="0 0 200 200"')) throw new Error('Expected a tile and a numeral in a 200 × 200 viewBox');

function emit(file, data) {
  if (existsSync(file) && readFileSync(file).equals(Buffer.from(data))) return;
  if (check) throw new Error('Stale product mark: ' + file);
  writeFileSync(file, data);
}

function png(artwork, size) {
  const tree = new Resvg(artwork, { fitTo: { mode: 'width', value: size } });
  const image = tree.render();
  try {
    return Buffer.from(image.asPng());
  } finally {
    image.free();
    tree.free();
  }
}

// Keep the native 80px Dock inset and the development channel's D badge.
function appIcon(badge) {
  const mark = svg.slice(svg.indexOf('>') + 1, svg.lastIndexOf('</svg>'));
  const label = badge ? `
    <rect x="710" y="766" width="208" height="208" rx="44" fill="${badge}"/>
    <path fill="#0a0a0a" fill-rule="evenodd" d="M770 817H808C841 817 860 837 860 869S841 921 808 921H770Z
      M797 840V898H807C825 898 832 887 832 869S825 840 807 840Z"/>` : '';
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
    <g transform="translate(80 80) scale(4.32)">${mark}</g>${label}</svg>`;
}

function ico(artwork, sizes) {
  const directory = Buffer.alloc(6 + 16 * sizes.length);
  directory.writeUInt16LE(1, 2);
  directory.writeUInt16LE(sizes.length, 4);
  let offset = directory.length;
  const layers = sizes.map((size, i) => {
    const bytes = png(artwork, size);
    const entry = 6 + 16 * i;
    directory[entry] = directory[entry + 1] = size === 256 ? 0 : size;
    directory.writeUInt16LE(1, entry + 4);
    directory.writeUInt16LE(32, entry + 6);
    directory.writeUInt32LE(bytes.length, entry + 8);
    directory.writeUInt32LE(offset, entry + 12);
    offset += bytes.length;
    return bytes;
  });
  return Buffer.concat([directory, ...layers]);
}

for (const file of [
  'assets/brand/puppy-dark.svg', 'assets/brand/puppy-dark-onboarding.svg',
  'web/public/puppyone.svg', 'web/public/puppyone-logo.svg',
  'web/public/puppy-folder-dark.svg', 'web/public/puppy-folder-lite.svg',
  'web/public/assets/brand/puppy/puppy-dark.svg', 'web/public/assets/brand/puppy/puppy-lite.svg',
]) emit(file, source);

// macOS tints the opaque part of the template. Leave a 1pt margin on all sides.
emit('assets/brand/puppy-menu-bar.svg',
  `<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="-12.5 -12.5 225 225"><path fill-rule="evenodd" d="${tile}${one}"/></svg>\n`);

const scene = 'desktop/app/src/app/ade_intro/scene/assets.js';
const original = readFileSync(scene, 'utf8');
const data = 'data:image/svg+xml;base64,' + source.toString('base64');
const entry = /"puppy":\s*\[[^\]]*\]/;
if (!entry.test(original)) throw new Error('Missing puppy artwork in ADE intro');
emit(scene, original.replace(entry, `"puppy": ["${data}", "${data}"]`));

const square = png(svg, 512);
for (const file of ['web/public/puppyone-logo.png', 'web/public/PuppyAgentLOGO.png', 'cli/skills/puppyone/assets/logo.png']) {
  emit(file, square);
}
emit('cli/skills/puppyone/assets/icon.png', png(svg, 256));
const favicon = ico(svg, [16, 32, 48, 64, 128, 256]);
emit('web/app/favicon.ico', favicon);
emit('web/public/icons/puppyone.ico', favicon);

const windowsSizes = [16, 24, 32, 48, 64, 128, 256];
emit('assets/brand/puppy/puppy-app-image.png', png(appIcon(), 1024));
emit('assets/brand/puppy/puppy-app-image-dev.png', png(appIcon('#ffbd2a'), 1024));
emit('assets/release/puppy-app-image.ico', ico(appIcon(), windowsSizes));
emit('assets/release/puppy-app-image-gpui-dev.ico', ico(appIcon('#38bdf8'), windowsSizes));
execFileSync('python3', ['tools/import-release-assets.py', ...(check ? ['--check'] : [])], { stdio: 'inherit' });
