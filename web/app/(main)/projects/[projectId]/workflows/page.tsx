import { redirect } from 'next/navigation';

// Keep bookmarks useful after the scheduled synchronization service retired.
export default async function WorkflowsPage({
  params,
}: Readonly<{ params: Promise<{ projectId: string }> }>) {
  const { projectId } = await params;
  redirect(`/projects/${encodeURIComponent(projectId)}/data`);
}
