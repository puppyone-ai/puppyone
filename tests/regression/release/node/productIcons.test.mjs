import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { PNG } from 'pngjs';

const read = file => readFileSync(new URL('../../../../' + file, import.meta.url));

test('the offline introduction and both themes use the current app mark', () => {
  const svg = read('assets/brand/puppy-lite.svg');
  for (const file of [
    'assets/brand/puppy-dark.svg', 'assets/brand/puppy-dark-onboarding.svg',
    'web/public/assets/brand/puppy/puppy-dark.svg', 'web/public/assets/brand/puppy/puppy-lite.svg',
    'web/public/puppyone-logo.svg', 'web/public/puppyone.svg',
  ]) assert.ok(read(file).equals(svg), file);
  const scene = read('desktop/app/src/app/ade_intro/scene/assets.js').toString();
  const embedded = 'data:image/svg+xml;base64,' + svg.toString('base64');
  assert.deepEqual(JSON.parse(scene.match(/"puppy":\s*(\[[^\]]*\])/)[1]), [embedded, embedded]);
});

test('all packaged icon sizes show a white tile, orange 1 and the channel badge', () => {
  const sample = (bytes, size, badge) => {
    const { data, width, height } = PNG.sync.read(bytes);
    assert.equal(width, size);
    assert.equal(height, size);
    const pixel = (x, y) => data.readUInt32BE((Math.floor(y * size) * size + Math.floor(x * size)) * 4);
    assert.equal(pixel(.25, .5), 0xffffffff);
    assert.equal(pixel(.58, .55), 0xff7a00ff);
    assert.equal(pixel(.74, .84), badge);
  };
  for (const [suffix, badge] of [['', 0xffffffff], ['-gpui-dev', 0x38bdf8ff]]) {
    const base = 'assets/release/puppy-app-image' + suffix;
    sample(read(base + '.png'), 1024, badge);
    const ico = read(base + '.ico');
    const sizes = [16, 24, 32, 48, 64, 128, 256];
    assert.equal(ico.readUInt16LE(4), sizes.length);
    sizes.forEach((size, index) => {
      const entry = 6 + index * 16;
      const offset = ico.readUInt32LE(entry + 12);
      const length = ico.readUInt32LE(entry + 8);
      assert.equal(ico[entry] || 256, size);
      sample(ico.subarray(offset, offset + length), size, badge);
    });
  }
});
