// Generated from po-client by npm run wasm:build.
export type Operation =
  | [name: 'computers.list']
  | [name: 'computers.enroll']
  | [name: 'computers.certificate', registration: string]
  | [name: 'screens.admit', project: string]
  | [name: 'history.changes', project: string]
  | [name: 'computers.status', project: string]
  | [name: 'computers.open', project: string]
  | [name: 'computers.configure', project: string]
  | [name: 'computers.presence', project: string]
  | [name: 'compute.status', project: string]
  | [name: 'compute.open', project: string]
  | [name: 'compute.catalog', project: string]
  | [name: 'apps.list', project: string]
  | [name: 'apps.origins', project: string]
  | [name: 'apps.link', project: string]
  | [name: 'apps.checkLink', project: string, link: string]
  | [name: 'apps.connect', project: string]
  | [name: 'apps.channels', project: string, connection: string]
  | [name: 'apps.bind', project: string]
  | [name: 'apps.remove', project: string, conversation: string]
  | [name: 'apps.decide', project: string, conversation: string]
  | [name: 'agents.list']
  | [name: 'agents.create']
  | [name: 'agents.read', agent: string]
  | [name: 'agents.update', agent: string]
  | [name: 'agents.remove', agent: string]
  | [name: 'agents.configureShell', agent: string]
  | [name: 'agents.executions', agent: string]
  | [name: 'projects.list']
  | [name: 'projects.create']
  | [name: 'projects.read', project: string]
  | [name: 'projects.update', project: string]
  | [name: 'projects.remove', project: string]
  | [name: 'projects.templates']
  | [name: 'projects.members', project: string]
  | [name: 'projects.addMember', project: string]
  | [name: 'projects.assignRole', project: string, member: string]
  | [name: 'projects.removeMember', project: string, member: string]
  | [name: 'projects.share', project: string]
  | [name: 'projects.rotateShare', project: string]
  | [name: 'projects.join', token: string]
  | [name: 'git.issue', project: string]
  | [name: 'git.health', project: string]
  | [name: 'git.rebuild', project: string]
  | [name: 'organizations.list']
  | [name: 'organizations.create']
  | [name: 'organizations.read', organization: string]
  | [name: 'organizations.entitlements', organization: string]
  | [name: 'organizations.update', organization: string]
  | [name: 'organizations.remove', organization: string]
  | [name: 'organizations.members', organization: string]
  | [name: 'organizations.invite', organization: string]
  | [name: 'organizations.assignRole', organization: string, member: string]
  | [name: 'organizations.removeMember', organization: string, member: string]
  | [name: 'organizations.leave', organization: string]
  | [name: 'organizations.invitations', organization: string]
  | [name: 'organizations.cancelInvitation', organization: string, invitation: string]
  | [name: 'organizations.acceptInvitation', invitation: string]
  | [name: 'access.registrations']
  | [name: 'access.requested', registration: string]
  | [name: 'access.apply']
  | [name: 'links.review', connection: string]
  | [name: 'links.decide', connection: string]
  | [name: 'access.invitations', project: string]
  | [name: 'access.requests', project: string]
  | [name: 'access.grants', project: string]
  | [name: 'access.sessions', project: string]
  | [name: 'access.invite', project: string]
  | [name: 'access.revoke', project: string, invitation: string]
  | [name: 'access.decide', project: string, request: string]
  | [name: 'access.update', project: string, grant: string]
  | [name: 'access.disconnect', project: string, session: string]
  | [name: 'templates.list']
  | [name: 'templates.status']
  | [name: 'templates.read', template: string]
  | [name: 'templates.instantiate', template: string]
  | [name: 'published.resource', project: string]
  | [name: 'published.list', project: string]
  | [name: 'published.read', project: string]
  | [name: 'published.raw', project: string]
  | [name: 'published.signInline', project: string]
  | [name: 'published.signDownload', project: string]
  | [name: 'published.stat', project: string]
  | [name: 'published.tree', project: string]
  | [name: 'published.write', project: string]
  | [name: 'published.mkdir', project: string]
  | [name: 'published.move', project: string]
  | [name: 'published.remove', project: string]
  | [name: 'published.commits', project: string]
  | [name: 'published.commit', project: string]
  | [name: 'published.head', project: string]
  | [name: 'published.rollback', project: string]
  | [name: 'published.diff', project: string]
  | [name: 'published.conflicts', project: string]
  | [name: 'published.conflict', project: string, conflict: string]
  | [name: 'published.resolve', project: string, conflict: string]
  | [name: 'history.audit', path: string]
  | [name: 'history.project']
  | [name: 'imports.list']
  | [name: 'imports.create']
  | [name: 'imports.read', job: string]
  | [name: 'imports.cancel', job: string]
  | [name: 'ingest.health']
  | [name: 'ingest.read', task: string]
  | [name: 'ingest.batch']
  | [name: 'ingest.remove', task: string]
  | [name: 'tools.list']
  | [name: 'tools.create']
  | [name: 'tools.byPath', path: string]
  | [name: 'tools.byProject', project: string]
  | [name: 'tools.read', tool: string]
  | [name: 'tools.update', tool: string]
  | [name: 'tools.remove', tool: string]
  | [name: 'oauth.authorize', provider: string]
  | [name: 'oauth.finish', provider: string]
  | [name: 'oauth.status', provider: string]
  | [name: 'oauth.disconnect', provider: string]
  | [name: 'deployment.read']
  | [name: 'account.methods']
  | [name: 'account.initialize']
  | [name: 'uploads.begin']
  | [name: 'uploads.part']
  | [name: 'uploads.complete']
  | [name: 'uploads.completeBatch']
  | [name: 'uploads.cancel']
  | [name: 'uploads.submit']
  | [name: 'etl.health']
  | [name: 'etl.batch']
  | [name: 'etl.read', task: string]
  | [name: 'etl.remove', task: string]
  | [name: 'mcp.list']
  | [name: 'mcp.create']
  | [name: 'mcp.read', endpoint: string]
  | [name: 'mcp.byPath', path: string]
  | [name: 'mcp.update', endpoint: string]
  | [name: 'mcp.remove', endpoint: string]
  | [name: 'mcp.regenerate', endpoint: string]
  | [name: 'sandbox.list']
  | [name: 'sandbox.create']
  | [name: 'sandbox.read', endpoint: string]
  | [name: 'sandbox.byPath', path: string]
  | [name: 'sandbox.update', endpoint: string]
  | [name: 'sandbox.remove', endpoint: string]
  | [name: 'sandbox.regenerate', endpoint: string]
  | [name: 'surfaces.list']
  | [name: 'surfaces.create']
  | [name: 'surfaces.types']
  | [name: 'surfaces.read', surface: string]
  | [name: 'surfaces.update', surface: string]
  | [name: 'surfaces.remove', surface: string]
  | [name: 'surfaces.rename', surface: string]
  | [name: 'surfaces.regenerate', surface: string]
  | [name: 'surfaces.activate', project: string, surface: string]
  | [name: 'surfaces.pause', project: string, surface: string]
  | [name: 'surfaces.resume', project: string, surface: string]
  | [name: 'surfaces.forProject', project: string]
  | [name: 'surfaces.add', project: string]
  | [name: 'surfaces.enable', project: string]
  | [name: 'surfaces.edit', project: string, surface: string]
  | [name: 'surfaces.delete', project: string, surface: string]
  | [name: 'activity.items']
  | [name: 'resources.identity', project: string]
  | [name: 'resources.dashboard', project: string]
  | [name: 'resources.scopes', project: string]
  | [name: 'resources.createScope', project: string]
  | [name: 'resources.editScope', project: string, scope: string]
  | [name: 'resources.deleteScope', project: string, scope: string]
  | [name: 'database.create']
  | [name: 'database.list']
  | [name: 'database.read', source: string]
  | [name: 'database.remove', source: string]
  | [name: 'database.tables', source: string]
  | [name: 'database.preview', source: string, table: string]
  | [name: 'database.save', source: string]
  | [name: 'sync.providers']
  | [name: 'sync.resources', provider: string]
  | [name: 'sync.create']
  | [name: 'sync.list']
  | [name: 'sync.edit', binding: string]
  | [name: 'sync.remove', binding: string]
  | [name: 'sync.trigger', binding: string]
  | [name: 'sync.pause', binding: string]
  | [name: 'sync.resume', binding: string]
  | [name: 'sync.refresh', binding: string]
  | [name: 'sync.runs', binding: string]
  | [name: 'sync.run', run: string]
  | [name: 'sync.failed']
  | [name: 'sync.status']
  | [name: 'sync.bootstrap']
  | [name: 'sync.pull']
  | [name: 'sync.push', path: string]
  | [name: 'github.status', project: string]
  | [name: 'github.connect', project: string]
  | [name: 'github.configure', project: string]
  | [name: 'github.disconnect', project: string]
  | [name: 'github.repos', project: string]
  | [name: 'github.branches', project: string]
  | [name: 'github.pull', project: string]
  | [name: 'github.push', project: string]
  | [name: 'github.logs', project: string]
  | [name: 'account.beginOAuth']
  | [name: 'account.readSession']
  | [name: 'account.refresh']
  | [name: 'account.subscribe']
  | [name: 'account.signInWithOtp']
  | [name: 'account.signInWithPassword']
  | [name: 'account.signUp']
  | [name: 'account.verifyOtp']
  | [name: 'account.resend']
  | [name: 'account.resetPassword']
  | [name: 'account.updateUser']
  | [name: 'account.signOut']
  | [name: 'account.delegated']
  | [name: 'account.exchange']
  | [name: 'screens.personal', registration: string]
  | [name: 'folders.tunnel', folder: string]
  | [name: 'screens.signal', project: string]
  | [name: 'screens.rfb', project: string]
  | [name: 'agent.capabilities', project: string]
  | [name: 'agent.submit', project: string]
  | [name: 'agent.receipt', project: string, request: string]
  | [name: 'agent.run', project: string, run: string]
  | [name: 'agent.sessions', project: string]
  | [name: 'agent.events', project: string, session: string]
  | [name: 'agent.history', project: string, session: string]
  | [name: 'agent.follow', project: string, run: string]
  | [name: 'agent.stop', project: string, run: string]
  | [name: 'agent.decide', project: string, run: string, call: string]
  | [name: 'agent.answer', project: string, run: string, question: string]
  | [name: 'workspace.list', project: string]
  | [name: 'workspace.read', project: string]
  | [name: 'workspace.write', project: string]
  | [name: 'workspace.change', project: string]
  | [name: 'workspace.events', project: string];

export const sharedEndpoints = [
  ['GET', '/api/v1/mcp-endpoints', 'mcp.list'],
  ['POST', '/api/v1/mcp-endpoints', 'mcp.create'],
  ['GET', '/api/v1/mcp-endpoints/{endpoint}', 'mcp.read'],
  ['GET', '/api/v1/mcp-endpoints/by-path/{*path}', 'mcp.byPath'],
  ['PUT', '/api/v1/mcp-endpoints/{endpoint}', 'mcp.update'],
  ['DELETE', '/api/v1/mcp-endpoints/{endpoint}', 'mcp.remove'],
  ['POST', '/api/v1/mcp-endpoints/{endpoint}/regenerate-key', 'mcp.regenerate'],
  ['GET', '/api/v1/sandbox-endpoints', 'sandbox.list'],
  ['POST', '/api/v1/sandbox-endpoints', 'sandbox.create'],
  ['GET', '/api/v1/sandbox-endpoints/{endpoint}', 'sandbox.read'],
  ['GET', '/api/v1/sandbox-endpoints/by-path/{*path}', 'sandbox.byPath'],
  ['PUT', '/api/v1/sandbox-endpoints/{endpoint}', 'sandbox.update'],
  ['DELETE', '/api/v1/sandbox-endpoints/{endpoint}', 'sandbox.remove'],
  ['POST', '/api/v1/sandbox-endpoints/{endpoint}/regenerate-key', 'sandbox.regenerate'],
  ['GET', '/api/v1/access/surfaces', 'surfaces.list'],
  ['POST', '/api/v1/access/surfaces', 'surfaces.create'],
  ['GET', '/api/v1/access/surfaces/types', 'surfaces.types'],
  ['GET', '/api/v1/access/surfaces/{surface}', 'surfaces.read'],
  ['PATCH', '/api/v1/access/surfaces/{surface}', 'surfaces.update'],
  ['DELETE', '/api/v1/access/surfaces/{surface}', 'surfaces.remove'],
  ['PATCH', '/api/v1/access/surfaces/{surface}/rename', 'surfaces.rename'],
  ['POST', '/api/v1/access/surfaces/{surface}/regenerate-key', 'surfaces.regenerate'],
  ['POST', '/api/v1/projects/{project}/access/surfaces/{surface}/activate-agent', 'surfaces.activate'],
  ['POST', '/api/v1/projects/{project}/access/surfaces/{surface}/pause', 'surfaces.pause'],
  ['POST', '/api/v1/projects/{project}/access/surfaces/{surface}/resume', 'surfaces.resume'],
  ['GET', '/api/v1/projects/{project}/access/surfaces', 'surfaces.forProject'],
  ['POST', '/api/v1/projects/{project}/access/surfaces', 'surfaces.add'],
  ['POST', '/api/v1/projects/{project}/access/surfaces/enable-target', 'surfaces.enable'],
  ['PATCH', '/api/v1/projects/{project}/access/surfaces/{surface}', 'surfaces.edit'],
  ['DELETE', '/api/v1/projects/{project}/access/surfaces/{surface}', 'surfaces.delete'],
  ['GET', '/api/v1/activity/items', 'activity.items'],
  ['GET', '/api/v1/projects/{project}/access-point', 'resources.identity'],
  ['GET', '/api/v1/projects/{project}/dashboard/resources', 'resources.dashboard'],
  ['GET', '/api/v1/projects/{project}/scopes', 'resources.scopes'],
  ['POST', '/api/v1/projects/{project}/scopes', 'resources.createScope'],
  ['PATCH', '/api/v1/projects/{project}/scopes/{scope}', 'resources.editScope'],
  ['DELETE', '/api/v1/projects/{project}/scopes/{scope}', 'resources.deleteScope'],
  ['POST', '/api/v1/imports/database/sources', 'database.create'],
  ['GET', '/api/v1/imports/database/sources', 'database.list'],
  ['GET', '/api/v1/imports/database/sources/{source}', 'database.read'],
  ['DELETE', '/api/v1/imports/database/sources/{source}', 'database.remove'],
  ['GET', '/api/v1/imports/database/sources/{source}/tables', 'database.tables'],
  ['GET', '/api/v1/imports/database/sources/{source}/tables/{table}/preview', 'database.preview'],
  ['POST', '/api/v1/imports/database/sources/{source}/save', 'database.save'],
  ['GET', '/api/v1/synchronize/providers', 'sync.providers'],
  ['GET', '/api/v1/synchronize/providers/{provider}/resources', 'sync.resources'],
  ['POST', '/api/v1/synchronize/bindings', 'sync.create'],
  ['GET', '/api/v1/synchronize/bindings', 'sync.list'],
  ['PATCH', '/api/v1/synchronize/bindings/{binding}', 'sync.edit'],
  ['DELETE', '/api/v1/synchronize/bindings/{binding}', 'sync.remove'],
  ['PATCH', '/api/v1/synchronize/bindings/{binding}/trigger', 'sync.trigger'],
  ['POST', '/api/v1/synchronize/bindings/{binding}/pause', 'sync.pause'],
  ['POST', '/api/v1/synchronize/bindings/{binding}/resume', 'sync.resume'],
  ['POST', '/api/v1/synchronize/bindings/{binding}/refresh', 'sync.refresh'],
  ['GET', '/api/v1/synchronize/bindings/{binding}/runs', 'sync.runs'],
  ['GET', '/api/v1/synchronize/runs/{run}', 'sync.run'],
  ['GET', '/api/v1/synchronize/failed-runs', 'sync.failed'],
  ['GET', '/api/v1/synchronize/status', 'sync.status'],
  ['POST', '/api/v1/synchronize/bootstrap', 'sync.bootstrap'],
  ['POST', '/api/v1/synchronize/pull', 'sync.pull'],
  ['POST', '/api/v1/synchronize/push/{*path}', 'sync.push'],
  ['GET', '/api/v1/projects/{project}/synchronize/github/binding', 'github.status'],
  ['POST', '/api/v1/projects/{project}/synchronize/github/binding', 'github.connect'],
  ['PATCH', '/api/v1/projects/{project}/synchronize/github/binding', 'github.configure'],
  ['DELETE', '/api/v1/projects/{project}/synchronize/github/binding', 'github.disconnect'],
  ['GET', '/api/v1/projects/{project}/synchronize/github/repos', 'github.repos'],
  ['GET', '/api/v1/projects/{project}/synchronize/github/branches', 'github.branches'],
  ['POST', '/api/v1/projects/{project}/synchronize/github/pull', 'github.pull'],
  ['POST', '/api/v1/projects/{project}/synchronize/github/push', 'github.push'],
  ['GET', '/api/v1/projects/{project}/synchronize/github/logs', 'github.logs'],
] as const;
