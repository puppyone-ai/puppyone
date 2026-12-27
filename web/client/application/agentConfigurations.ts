import { json } from '../cloud_access/api';

const payload = (data: unknown) => ({ body: JSON.stringify(data) });

export const agentConfigurations = {
  list: <T>(project: string) => json<T>(['agents.list'], undefined, 'project_id=' + encodeURIComponent(project)),
  details: <T>(id: string) => json<T>(['agents.read', id]),
  executions: <T>(id: string) => json<T>(['agents.executions', id], undefined, 'limit=10'),
  save: (id: string, input: unknown) => json(['agents.update', id], payload(input)),
  configureShell: (id: string, input: unknown) => json(['agents.configureShell', id], payload(input)),
  create: <T>(input: unknown) => json<T>(['agents.create'], payload(input)),
  createMcp: (input: unknown) => json<{ id: string }>(['mcp.create'], payload(input)),
  createSandbox: (input: unknown) => json<{ id: string }>(['sandbox.create'], payload(input)),
  remove: (id: string) => json(['agents.remove', id]),
};
