import { publicData } from '@/client/cloud_access/api';

export type ProjectTableJSON = unknown;

export async function fetchProjectTableData(
  projectId: string,
  tableId: string
): Promise<ProjectTableJSON | undefined> {
  try {
    return await publicData(['samples.table', projectId, tableId]);
  } catch {
    return undefined;
  }
}

export async function fetchProjectTablesData(
  projectId: string,
  tableIds: string[]
): Promise<Record<string, ProjectTableJSON | undefined>> {
  const entries = await Promise.all(
    tableIds.map(
      async id => [id, await fetchProjectTableData(projectId, id)] as const
    )
  );
  return Object.fromEntries(entries);
}
