// Historical asset importers only. Current WebView builds read this repository.
import path from 'node:path';
import {readFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
export const {commit: productCommit} = JSON.parse(readFileSync(new URL('./product-source.json', import.meta.url), 'utf8'));

export function resolveProductRoot(checkout = process.env.PUPPYONE_PRODUCT_ROOT) {
  if (!checkout) throw new Error(`Set PUPPYONE_PRODUCT_ROOT to the archived asset source at ${productCommit}.`);
  const product = path.resolve(root, checkout);
  const head = execFileSync('git', ['rev-parse', 'HEAD'], {cwd: product, encoding: 'utf8'}).trim();
  if (head !== productCommit) throw new Error(`Product checkout ${product} is at ${head}; product-source.json pins ${productCommit}.`);
  return product;
}
