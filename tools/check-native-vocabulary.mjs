// User-facing vocabulary gate for the native-only copy (assets/native-locales/*.json).
//
// Reads the generated rules (`scripts/user-vocabulary-rules.json`) and matcher
// (`scripts/check-user-vocabulary.mjs`) directly from this repository. The
// baseline exempts strings that predate the gate and may only shrink.
//
// Usage: node tools/check-native-vocabulary.mjs [--prune]
import path from 'node:path';
import {readdirSync, readFileSync, writeFileSync} from 'node:fs';
import {fileURLToPath, pathToFileURL} from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = root; // the Rust workspace is the repository root
const baselinePath = 'tools/native-vocabulary-baseline.json';
const nativeLocalesDir = path.join(root, 'assets/native-locales');
const {findVocabularyViolations, compareVocabularyBaseline, rulesPath} =
  await import(pathToFileURL(path.join(repoRoot, 'scripts/check-user-vocabulary.mjs')).href);
const {rules} = JSON.parse(readFileSync(path.join(repoRoot, rulesPath), 'utf8'));
const localeEntries = readdirSync(nativeLocalesDir)
  .filter((name) => name.endsWith('.json'))
  .sort()
  .map((name) => ({
    file: `assets/native-locales/${name}`,
    catalog: JSON.parse(readFileSync(path.join(nativeLocalesDir, name), 'utf8')),
  }));
const violations = findVocabularyViolations(rules, localeEntries);
const baseline = JSON.parse(readFileSync(path.join(root, baselinePath), 'utf8'));
const {current, added, stale} = compareVocabularyBaseline(baseline.violations, violations);

if (process.argv.includes('--prune')) {
  writeFileSync(path.join(root, baselinePath),
    JSON.stringify({...baseline, violations: baseline.violations.filter((id) => current.includes(id))}, null, 2) + '\n');
  console.log(`Pruned ${stale.length} fixed exemptions from ${baselinePath}`);
  process.exit(0);
}
if (added.length) {
  throw new Error(`Native copy uses system-view wording:\n${added.map((v) => `  ${v.message}`).join('\n')}`);
}
if (stale.length) {
  throw new Error(`${baselinePath} exempts strings that no longer violate (run with --prune):\n  ${stale.join('\n  ')}`);
}
console.log(`Native vocabulary verified: ${rules.length} rules, ${current.length} baseline exemptions`);
