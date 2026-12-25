// Use the same pinned WebAssembly renderer on macOS and Linux. No system fonts,
// network fetches or per-platform image encoders enter the generated catalog.
import { readFileSync } from 'node:fs';
import { initWasm, Resvg } from '@resvg/resvg-wasm';
import { PNG } from 'pngjs';

await initWasm(readFileSync(new URL(import.meta.resolve('@resvg/resvg-wasm/index_bg.wasm'))));

export function chatgptMask(png) {
  return Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ' +
    'viewBox="250 250 1906 1906"><image width="2406" height="2406" xlink:href="data:image/png;base64,' +
    png.toString('base64') + '"/></svg>\n');
}

// Plain image views cannot apply a theme tint. Derive both inks from the
// exact same cropped alpha mask as the sidebar and launcher.
export function themedKnot(mask) {
  const image = PNG.sync.read(raster('chatgpt-mark.svg', mask));
  function ink(value) {
    for (let i = 0; i < image.data.length; i += 4) {
      image.data[i] = image.data[i + 1] = image.data[i + 2] = value;
    }
    return PNG.sync.write(image);
  }
  return { light: ink(0), dark: ink(255) };
}

export function raster(source, bytes) {
  let input = bytes;
  if (source.endsWith('.png')) {
    const { width, height } = PNG.sync.read(bytes);
    input = '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ' +
      `width="${width}" height="${height}"><image width="${width}" height="${height}" ` +
      `xlink:href="data:image/png;base64,${bytes.toString('base64')}"/></svg>`;
  }
  const svg = new Resvg(input, { fitTo: { mode: 'width', value: 120 } });
  const image = svg.render();
  try {
    const png = Buffer.from(image.asPng());
    if (!image.pixels.some((v, i) => i % 4 === 3 && v)) throw new Error('Empty artwork: ' + source);
    return png;
  } finally {
    image.free();
    svg.free();
  }
}

// Match desktop's tint_navigation_pixels for opaque tiles. Transparent marks
// already supply the correct coverage. Only the alpha channel is used as ink.
export function navigationMask(png) {
  const image = PNG.sync.read(png);
  const data = image.data;
  let dark = 0, light = 0;
  const value = i => Math.min(data[i], data[i + 1], data[i + 2]);
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] > 127) value(i) > 127 ? light++ : dark++;
  }
  if ((light + dark) * 5 <= data.length) return png;
  for (let i = 0; i < data.length; i += 4) {
    const contrast = dark >= light ? value(i) : 255 - value(i);
    data[i + 3] = Math.floor(data[i + 3] * Math.max(0, Math.min(255, (contrast - 96) * 3)) / 255);
  }
  if (!data.some((v, i) => i % 4 === 3 && v)) throw new Error('Opaque tile produced a blank navigation mark');
  return PNG.sync.write(image);
}
