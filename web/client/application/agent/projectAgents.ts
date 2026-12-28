import { unwrapMaybeEnvelope } from '../envelope';
import { raw } from '../../cloud_access/api';

export async function projectAgents(project: string, signal?: AbortSignal): Promise<string[]> {
  const response = await raw<unknown>(['agents.list'], { signal }, `project_id=${encodeURIComponent(project)}`);
  const items = unwrapMaybeEnvelope<unknown>(response);
  if (!Array.isArray(items)) return [];
  const sorted = [...items].sort((a, b) => {
    const ad = a && typeof a === 'object' && (a as { is_default?: unknown }).is_default === true ? 0 : 1;
    const bd = b && typeof b === 'object' && (b as { is_default?: unknown }).is_default === true ? 0 : 1;
    return ad - bd;
  });
  return sorted
    .map(item => (item && typeof item === 'object' ? (item as { id?: unknown }).id : null))
    .filter((id): id is string => typeof id === 'string' && id.length > 0);
}
