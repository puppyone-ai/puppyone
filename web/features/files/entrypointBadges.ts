import type { EntrypointBadge } from './DataLayoutContext';

export function entrypointBadgeKey(badge: Pick<EntrypointBadge, 'resourceKind' | 'id'>): string {
  return `${badge.resourceKind}:${badge.id}`;
}
