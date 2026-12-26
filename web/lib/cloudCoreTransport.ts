import type { CloudTransport } from '@puppyone/cloud-core';
import { sharedEndpoints, type Operation } from '@/packages/client-wasm/operations';
import { json } from '@/client/bindings/api';

function expression(template: string) {
  const source = template.replace(/\{\*\w+\}|\{\w+\}/g, slot => slot.startsWith('{*') ? '(.+)' : '([^/]+)');
  return new RegExp('^' + source + '$');
}

// A literal such as /types takes precedence over /{surface}. Nothing outside
// this generated subset of Cloud Access is addressable through the package.
const routes = sharedEndpoints.map(([method, template, name]) => ({
  method, name, pattern: expression(template), variables: template.split('{').length - 1,
})).sort((a, b) => a.variables - b.variables);

async function run<T>(method: string, endpoint: string, value?: unknown): Promise<T> {
  const index = endpoint.indexOf('?');
  const path = index < 0 ? endpoint : endpoint.slice(0, index);
  const query = index < 0 ? '' : endpoint.slice(index + 1);
  for (const route of routes) {
    if (route.method !== method) continue;
    const match = path.match(route.pattern);
    if (match) {
      const action = [route.name, ...match.slice(1).map(decodeURIComponent)] as Operation;
      return json<T>(action, value === undefined ? undefined : { body: JSON.stringify(value) }, query);
    }
  }
  throw new Error('unknown_cloud_operation');
}

export const webCloudTransport: CloudTransport = {
  get: path => run('GET', path),
  post: (path, value) => run('POST', path, value),
  put: (path, value) => run('PUT', path, value),
  patch: (path, value) => run('PATCH', path, value),
  del: path => run('DELETE', path),
};
