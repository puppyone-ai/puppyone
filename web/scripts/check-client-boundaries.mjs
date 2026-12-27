// Check the production import graph and executable syntax, including aliases,
// re-exports and lazy loading. This enforces layering. It is not a sandbox.
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const script = fileURLToPath(import.meta.url);
const root = dirname(dirname(script));
const server = new Set([
  'middleware', 'lib/relayUpgrade', 'lib/server-env', 'lib/server-deployment',
  'app/api/_shared/transfer', 'app/api/backend/[...path]/route',
  'app/api/deployment/route', 'app/api/health/route', 'app/api/ingest/route', 'app/api/upload/route',
  'app/auth/_shared/initialize', 'app/auth/_shared/serverClient',
  'app/auth/callback/route', 'app/auth/confirm/route',
]);
const internal = new Set([
  'client/application/files/session',
  'client/application/files/workspace', 'client/application/personal/admission',
]);
const auth = new Set([
  'client/browser/account/login', 'client/browser/account/actions', 'client/browser/account/completion',
  'client/browser/account/handoff', 'client/browser/account/delegatedContext', 'client/browser/credentials',
]);
const adapters = new Map([
  ['client/browser/http', ['fetch']],
  ['client/browser/transfers', ['fetch', 'XMLHttpRequest']],
  ['client/browser/realtime', ['WebSocket', 'RTCPeerConnection']],
  // The local reader rejects network schemes, including relative URLs.
  ['shared-ui/src/editor/localPreview', ['fetch']],
]);
const network = new Set([
  'fetch', 'XMLHttpRequest', 'WebSocket', 'WebSocketStream', 'RTCPeerConnection',
  'webkitRTCPeerConnection', 'EventSource', 'WebTransport', 'sendBeacon',
]);
const sensitive = /^(?:client\/(?:browser|bindings)\/|client\/cloud_access\/account$|client\/(?:server_access|cloud_access)\/(?:api|shared)$|packages\/.*-wasm\/)/;
const sdk = /^(?:@supabase\/|supabase(?:\/|$))/;
const transports = /^(?:(?:node:)?(?:https?|net|tls|dgram|http2)|undici|axios|ky|got|ws|isomorphic-ws|socket\.io-client|cross-fetch|node-fetch|whatwg-fetch|isomorphic-fetch|eventsource|graphql-request)(?:\/|$)/;
const product = /^(?:client(?:\/|$)|packages\/(?:client-wasm|ssh-wasm|cloud-core)(?:\/|$)|@puppyone\/cloud-core(?:\/|$)|config\/api$)/;
const application = 'client/application/';
const ui = /^(?:app|components|contexts|features|hooks)(?:\/|$)|^(?:react|next)(?:\/|$)/;
const strip = path => path.replace(/\.[cm]?[jt]sx?$/, '').replace(/\/index$/, '');

function resolveModule(from, name) {
  const clean = name.split(/[?#]/, 1)[0].replaceAll('\\', '/');
  const path = clean.startsWith('.') ? posix.join(posix.dirname(from), clean)
    : posix.normalize(clean.replace(/^@?\//, ''));
  return strip(path.replace(/^node_modules\//, ''));
}

// A namespace, a lazy import or a star export can also expose the subscription.
function importsValue(node, name) {
  if (ts.isImportTypeNode(node) || node.importClause?.isTypeOnly || node.isTypeOnly) return false;
  const selection = node.importClause?.namedBindings ?? node.exportClause;
  if (!selection?.elements) return true;
  return selection.elements.some(item => !item.isTypeOnly && (item.propertyName ?? item.name).text === name);
}

function directoryImport(from, target, node) {
  if (target === 'swr' && !(node.importClause?.name && !node.importClause.namedBindings)
      && importsValue(node, 'mutate')) return 'use the current login’s SWR provider';
  if (target === 'client/application/projects/catalog' && from !== 'lib/hooks/useData'
      && importsValue(node, 'getProjects')) return 'use the shared project directory';
  const catalog = 'features/ade/store/useComputerCatalog';
  const personal = 'features/ade/store/usePersonalComputers';
  if (['lib/deployment', 'client/application/deployment'].includes(target) && from !== 'contexts/Deployment') {
    return 'use the shared DeploymentProvider';
  }
  if (target === 'client/application/computers' && from !== personal && importsValue(node, 'watchPersonalComputers')) {
    return 'personal inventory subscriptions belong to usePersonalComputers';
  }
  if (from === catalog) return;
  if (target === personal || (from.startsWith('features/ade/') && target === 'lib/hooks/useData'
      && importsValue(node, 'useProjects'))) return 'use the account-scoped computer catalog';
}

function viewImport(from, target, node) {
  const directory = directoryImport(from, target, node);
  if (directory) return directory;
  if (server.has(target) && !(from === 'app/layout' && target === 'lib/server-deployment')) {
    return 'server-only import';
  }
  if (product.test(target) && (!target.startsWith(application) || internal.has(target))) {
    return 'use a public Application operation';
  }
  if (/^(?:tests|scripts|prototype-first-run)\//.test(target)) return 'non-production import';
}

function peerAdapter(from, target, node) {
  const selection = node.importClause?.namedBindings;
  return from.startsWith('client/server_access/screen/') && target === 'client/browser/realtime'
    && selection && ts.isNamedImports(selection) && !node.importClause.name
    && selection.elements.every(item => ['createPeer', 'peerSupported'].includes((item.propertyName ?? item.name).text));
}

function clientDirection(from, target) {
  if (ui.test(target) || server.has(target)) return 'Client must not depend on views or Next server routes';
  const adapter = /^client\/(?:browser|bindings)\//.test(from);
  const access = /^client\/(?:server_access|cloud_access)(?:\/|$)/;
  if ((adapter || access.test(from)) && (target === 'client/application' || target.startsWith(application))) {
    return 'Application owns orchestration, pass the data or a scoped operation down';
  }
  if (adapter && access.test(target)) return 'adapters must not import Access';
  if (access.test(from) && access.test(target) && target.split('/')[1] !== from.split('/')[1]) {
    return 'Application coordinates services';
  }
}

function accountImport(from, target, node) {
  if (target === 'client/cloud_access/account' && from !== 'client/application/account/index') {
    return 'account setup belongs to Application';
  }
  if (target === 'client/bindings/account' && from !== 'client/cloud_access/account'
      && from !== 'client/browser/credentials' && !from.startsWith('client/browser/account/')) {
    return 'only account adapters admit SDK operations';
  }
  if (target === 'client/bindings/api' && from !== 'client/cloud_access/account'
      && (importsValue(node, 'initializeSignIn') || importsValue(node, 'signInMethods'))) {
    return 'login operations belong to the account adapter';
  }
}

function credentialImport(from, target, node) {
  if (target === 'client/bindings/loginLease' && from !== 'client/browser/credentials'
      && (importsValue(node, 'observeLogin') || importsValue(node, 'retireLogin'))) {
    return 'only the credential adapter may replace a login';
  }
  if (target.startsWith('client/browser/account/') && !from.startsWith('client/browser/account/')
      && !(from === 'client/cloud_access/account' && target === 'client/browser/account/login')) {
    return 'account SDK calls belong to Cloud Access';
  }
  if (target === 'client/browser/credentials' && !from.startsWith('client/browser/')) {
    return 'credentials stay in browser adapters';
  }
}

function transportImport(from, target, node) {
  if (/^client\/browser\/(?:http|transfers|realtime)$/.test(target)
      && !/^client\/(?:browser|bindings)\//.test(from)
      && !peerAdapter(from, target, node)) {
    return 'transport must use an admitted binding';
  }
  if (from.startsWith(application) && /^client\/bindings\/(?:api|realtime|transfers|operations)$/.test(target)) {
    return 'select Cloud Access or Server Access first';
  }
}

function clientImport(from, target, node) {
  return clientDirection(from, target)
    ?? accountImport(from, target, node)
    ?? credentialImport(from, target, node)
    ?? transportImport(from, target, node);
}

function checkImport(from, target, node) {
  if (server.has(from)) return;
  if (sdk.test(target) && !auth.has(from)) return 'account SDK outside its adapter';
  if (transports.test(target)) return 'unapproved transport';
  if (!from.startsWith('client/')) {
    if (from === 'packages/cloud-core/src/transport' && target === 'packages/client-wasm/operations'
        && node.importClause?.isTypeOnly) return;
    if (from.startsWith('packages/cloud-core/') && target.startsWith('packages/cloud-core/')) return;
    return viewImport(from, target, node);
  }
  if (from.startsWith(application) && ts.isExportDeclaration(node) && !node.isTypeOnly && sensitive.test(target)) {
    return 'do not export raw adapters';
  }
  return clientImport(from, target, node);
}

function moduleTarget(node) {
  if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return node.moduleSpecifier;
  if (ts.isImportTypeNode(node)) return node.argument.literal;
  if (ts.isExternalModuleReference(node)) return node.expression;
  if (!ts.isCallExpression(node)) return;
  const expr = node.expression;
  if (expr.kind === ts.SyntaxKind.ImportKeyword || (ts.isIdentifier(expr) && expr.text === 'require')) {
    return node.arguments[0];
  }
}

function rawName(node) {
  if (ts.isElementAccessExpression(node) && ts.isStringLiteralLike(node.argumentExpression)) {
    return node.argumentExpression.text;
  }
  if (!ts.isIdentifier(node)) return;
  const { parent } = node;
  if (ts.isTypeNode(parent) || ts.isPropertySignature(parent)) return;
  if (ts.isPropertyAssignment(parent) && parent.name === node) return;
  if (ts.isBindingElement(parent) && parent.propertyName && parent.name === node) return;
  if (node.text === 'WebSocket' && ts.isPropertyAccessExpression(parent)
      && ['OPEN', 'CLOSING', 'CONNECTING', 'CLOSED'].includes(parent.name.text)) return;
  return node.text;
}

function inspect(from, node, file) {
  const ref = moduleTarget(node);
  if (ref) {
    if (!ts.isStringLiteralLike(ref)) return 'dynamic module name';
    const target = resolveModule(file, ref.text);
    const reason = checkImport(from, target, node);
    if (reason) return `${reason} (${ref.text})`;
  }
  if ((server.has(from) || from === 'app/layout') && ts.isStringLiteral(node) && node.text === 'use client') {
    return 'server exception cannot be client code';
  }
  if (server.has(from)) return;
  const name = rawName(node);
  if (network.has(name) && !adapters.get(from)?.includes(name)) return `${name} outside a browser adapter`;
  if (from.startsWith('client/') || from.startsWith('packages/cloud-core/')) return;
  if (['access_token', 'refresh_token', 'getSession', 'refreshSession', 'createBrowserClient',
    'NEXT_PUBLIC_API_URL', 'NEXT_PUBLIC_SUPABASE_URL', 'NEXT_PUBLIC_SUPABASE_ANON_KEY'].includes(name)) {
    return `${name} outside Client`;
  }
  if ((ts.isStringLiteralLike(node) || ts.isTemplateLiteralToken(node))
      && /\/api\/(?:v1|backend|ingest|upload|deployment)(?:[/?#]|$)/.test(node.text)) {
    return 'view contains a product endpoint';
  }
}

function rawImports(file, source) {
  const names = new Set();
  for (const item of source.statements) {
    if (!ts.isImportDeclaration(item) || item.importClause?.isTypeOnly) continue;
    if (!sensitive.test(resolveModule(file, item.moduleSpecifier.text))) continue;
    const bindings = item.importClause?.namedBindings;
    if (item.importClause?.name) names.add(item.importClause.name.text);
    if (bindings && ts.isNamedImports(bindings)) {
      for (const part of bindings.elements) if (!part.isTypeOnly) names.add(part.name.text);
    } else if (bindings) names.add(bindings.name.text);
  }
  return names;
}

function leaksImport(node, names) {
  if (ts.isExportSpecifier(node)) return names.has((node.propertyName ?? node.name).text);
  if (ts.isExportAssignment(node)) return names.has(node.expression.text);
  if (!ts.isVariableDeclaration(node) || !node.initializer) return false;
  const statement = node.parent.parent;
  return names.has(node.initializer.text) && statement.modifiers?.some(x => x.kind === ts.SyntaxKind.ExportKeyword);
}

export function violations(file, code) {
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true);
  const from = file.replace(/\.[cm]?[jt]sx?$/, '');
  const raw = from.startsWith(application) ? rawImports(file, source) : undefined;
  const found = [];
  function visit(node) {
    const reason = raw && leaksImport(node, raw) ? 'do not re-export adapter bindings' : inspect(from, node, file);
    if (reason) {
      const where = source.getLineAndCharacterOfPosition(node.getStart(source));
      found.push(`${file}:${where.line + 1}:${where.character + 1} ${reason}`);
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return found;
}

const ignored = new Set([
  'tests', 'scripts', 'prototype-first-run', 'wasm', 'ssh-wasm', 'node_modules',
  'dist', 'out', 'coverage', 'packages/desktop-ui', 'packages/client-wasm', 'packages/ssh-wasm',
]);
function *sources(directory = '') {
  for (const entry of readdirSync(resolve(root, directory), { withFileTypes: true })) {
    const file = posix.join(directory, entry.name);
    if (entry.name.startsWith('.') || entry.name === 'node_modules' || ignored.has(file)) continue;
    if (entry.isDirectory()) yield* sources(file);
    else if (/\.[cm]?[jt]sx?$/.test(file) && !/(?:^|\/)(?:.*\.config\.[^/]+|.*\.d\.ts)$/.test(file)) yield file;
  }
}

if (process.argv[1] && resolve(process.argv[1]) === script) {
  let count = 0;
  const errors = [];
  for (const file of sources()) {
    count++;
    errors.push(...violations(file, readFileSync(resolve(root, file), 'utf8')));
  }
  for (const message of errors) console.error(message);
  console.log(`Checked ${count} Web sources, ${errors.length} Client boundary violations.`);
  if (errors.length) process.exitCode = 1;
}
