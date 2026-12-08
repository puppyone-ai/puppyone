#!/usr/bin/env node
// Bundle the product's HTML visual editor (tools/html-visual-entry.tsx)
// against the product sources into assets/web/html-visual.{js,css}, with a
// provenance receipt (assets/web/html-visual.json). `--check` rebuilds in
// memory and fails when the committed assets or their sources drifted.
import {readFile, writeFile, mkdir} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import {root} from './product-bundle.mjs';
import {systemFonts} from './system-fonts.mjs';

const check = process.argv.includes('--check');
// The TS app's packages (node_modules) live at the repository root, beside tools/.
const product = path.resolve(root, process.argv.slice(2).find(a => !a.startsWith('--')) ?? '.');
const modules = path.join(product, 'node_modules');
const {build} = await import(pathToFileURL(path.join(modules, 'esbuild/lib/main.js')));
const source = p => path.join(product, p);
const alias = {
  'react': path.join(modules, 'react'), 'react-dom': path.join(modules, 'react-dom'),
  // Only the tooltip layer imports the package root, for isTooltipSuppressed;
  // the full barrel would bundle every viewer. A missing export fails the build.
  '@puppyone/shared-ui': source('web-ui/shared-ui/primitives/Tooltip.tsx'),
  '@puppyone/localization/core': source('web-ui/lib/localization/core/index.ts'),
  '@puppyone/localization/react': source('web-ui/lib/localization/react/index.ts'),
  '@puppyone/localization': source('web-ui/lib/localization/index.ts'),
};
// The surface's own styles and the tokens they read. Colours are overlaid by
// the native theme at runtime (src/editor/viewers/html_visual.rs).
const STYLES = [
  'web-ui/styles/fallback-theme.generated.css',
  'web-ui/styles/tokens.css',
  'web-ui/styles/typography/foundations.css',
  'web-ui/styles/typography/locales.css',
  'web-ui/styles/typography/roles.css',
  'web-ui/shared-ui/styles/control-geometry.css',
  'web-ui/shared-ui/styles/loading-mark.css',
  'web-ui/shared-ui/styles/floating-notice.css',
  'web-ui/shared-ui/styles/editor/html-editor.css',
  'web-ui/styles/tooltip.css',
];
const entry = await readFile(path.join(root, 'tools/html-visual-entry.tsx'), 'utf8');
const script = await build({
  absWorkingDir: product, stdin: {contents: entry, resolveDir: product, loader: 'tsx', sourcefile: 'html-visual-entry.tsx'},
  nodePaths: [modules], alias, bundle: true, write: false, format: 'iife', platform: 'browser', jsx: 'automatic',
  minify: true, legalComments: 'eof', target: 'safari16',
  define: {'process.env.NODE_ENV': '"production"', 'import.meta.env': JSON.stringify({DEV: false, PROD: true, MODE: 'production'})},
  loader: {'.css': 'empty', '.svg': 'empty', '.png': 'empty', '.woff2': 'empty'},
  metafile: true, outfile: 'html-visual.js', logLevel: 'error',
});
const styles = await build({
  absWorkingDir: product, stdin: {contents: STYLES.map(p => `@import ${JSON.stringify('./' + p)};`).join('\n'), resolveDir: product, loader: 'css'},
  bundle: true, write: false, minify: true, metafile: true, outfile: 'html-visual.css', logLevel: 'error',
  loader: {'.woff2': 'empty', '.woff': 'empty', '.ttf': 'empty', '.svg': 'empty', '.png': 'empty'},
  external: ['/fonts/*', '/assets/*'],
});
const inputs = [...new Set([...Object.keys(script.metafile.inputs), ...Object.keys(styles.metafile.inputs)])]
  .filter(p => !p.startsWith('<') && !p.startsWith('(disabled):') && p !== 'html-visual-entry.tsx' && !p.includes('node_modules/')).sort();
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const sourceHashes = Object.fromEntries(await Promise.all(inputs.map(async p => [p, hash(await readFile(path.resolve(product, p)))])));
const js = script.outputFiles[0].text;
// The surface is set in the system faces (`system-fonts.mjs`); no product
// font ships with it.
const css = systemFonts(styles.outputFiles[0].text);
const receipt = {
  sourceCommit: execFileSync('git', ['rev-parse', 'HEAD'], {cwd: product, encoding: 'utf8'}).trim(),
  entry: 'tools/html-visual-entry.tsx',
  entryHash: hash(entry),
  outputs: {'html-visual.js': hash(js), 'html-visual.css': hash(css)},
  sourceHashes,
};
const target = path.join(root, 'assets/web');
if (check) {
  const stale = [];
  for (const [name, text] of [['html-visual.js', js], ['html-visual.css', css]]) {
    const committed = await readFile(path.join(target, name), 'utf8').catch(() => null);
    if (committed !== text) stale.push(name);
  }
  const committed = JSON.parse(await readFile(path.join(target, 'html-visual.json'), 'utf8').catch(() => '{}'));
  if (JSON.stringify(committed.sourceHashes) !== JSON.stringify(sourceHashes)) stale.push('html-visual.json');
  if (stale.length) throw new Error(`Stale HTML visual editor assets: ${stale.join(', ')} (run node tools/import-html-visual.mjs)`);
  console.log(`HTML visual editor assets verified (${inputs.length} product sources)`);
} else {
  await mkdir(target, {recursive: true});
  await writeFile(path.join(target, 'html-visual.js'), js);
  await writeFile(path.join(target, 'html-visual.css'), css);
  await writeFile(path.join(target, 'html-visual.json'), JSON.stringify(receipt, null, 2) + '\n');
  console.log(`HTML visual editor imported: ${(js.length / 1024).toFixed(0)} KiB script, ${(css.length / 1024).toFixed(0)} KiB style, ${inputs.length} product sources`);
}
