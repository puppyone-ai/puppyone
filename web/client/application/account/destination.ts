/** Initialization is retryable. A validated next path takes precedence over
 * the starter project selected for a newly created Web account. */
export async function loginDestination(next: string | null, initialize: () => Promise<Response>) {
  let project: string | undefined;
  try {
    const response = await initialize();
    if (response.ok) {
      const id = (await response.json())?.data?.demo_project_id;
      if (typeof id === 'string' && /^[a-zA-Z0-9_-]+$/.test(id)) project = id;
    }
  } catch {
    // A transient failure does not invalidate the verified identity.
  }
  return next ?? (project ? `/projects/${project}/data` : '/home');
}
