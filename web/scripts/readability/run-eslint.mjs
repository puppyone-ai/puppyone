import { existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const inputs = ['web', 'packages'].filter(path => existsSync(`${root}/${path}`));
const result = spawnSync(process.execPath, [
  'web/node_modules/eslint/bin/eslint.js',
  '--config', 'web/eslint.config.mjs',
  '--suppressions-location', 'web/eslint-suppressions.json',
  ...inputs, ...process.argv.slice(2),
], { cwd: root, stdio: 'inherit' });
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
