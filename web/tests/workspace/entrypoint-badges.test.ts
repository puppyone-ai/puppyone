import { expect, it } from 'vitest';
import type { EntrypointBadge } from '@/features/files/DataLayoutContext';
import { entrypointBadgeKey } from '@/features/files/entrypointBadges';
import { endpointToPanelState, getEndpointEntries } from '@/features/files/components/access-points/utils';

const access: EntrypointBadge = {
  resourceKind: 'access', id: 'opaque', provider: 'mcp', direction: 'inbound', status: 'active',
};

it('deduplicates one surface mounted on several paths without coalescing different IDs', () => {
  const other = { ...access, id: 'second', name: 'Other' };
  const entries = new Map([['one', [access, other]], ['two', [access]]]);
  const rows = getEndpointEntries(entries, { nodes: {}, agents: {} });
  expect(rows.map(row => entrypointBadgeKey(row.ep))).toEqual(['access:opaque', 'access:second']);
  expect(rows.map(row => row.name)).toEqual(['mcp', 'Other']);
});

it('opens the exact MCP endpoint or agent attached to a row', () => {
  expect(endpointToPanelState(access, 'folder')).toEqual({
    type: 'mcp_config', nodeId: 'folder', mcpEndpointId: 'opaque',
  });
  expect(endpointToPanelState({ ...access, provider: 'agent:chat' }, 'folder')).toEqual({
    type: 'workspace_chat', nodeId: 'folder', agentId: 'opaque',
  });
});

it.each(['cli', 'git_remote', 'sandbox', 'sandbox_endpoint', 'unrecognized'])(
  'routes %s to the supported access overview', provider => {
    expect(endpointToPanelState({ ...access, provider }, '')).toMatchObject({ type: 'access_list', view: 'overview' });
  },
);
