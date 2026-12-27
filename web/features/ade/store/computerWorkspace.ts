import { AgentClient } from '@/client/application/agent/client';
import type { CloudProjectFiles, CloudProjectFilesInput } from '@/features/cloud-files/cloudDataPort';

/** One cloud project inside one account's pool. The Agent client has no I/O
 * until called. Opening chat must never open the live filesystem or Screen. */
export class ComputerWorkspace {
  private readonly lifetime = new AbortController();
  readonly signal = this.lifetime.signal;
  private agentClient?: AgentClient;
  private currentFiles?: CloudProjectFiles;

  constructor(private readonly userId: string | null, readonly projectId: string) {}

  chat(agentId = '') {
    this.signal.throwIfAborted();
    // Only the hosted submission carries an extra agent identity constraint.
    if (agentId) return new AgentClient(this.projectId, agentId);
    return this.agentClient ??= new AgentClient(this.projectId);
  }

  files(
    create: (input: CloudProjectFilesInput) => CloudProjectFiles,
    projectName: string,
    writable: boolean,
    generation?: string | null,
  ) {
    if (!this.userId || this.signal.aborted) return null;
    const current = this.currentFiles;
    const pinned = current?.pinnedGeneration();
    if (current && current.writable === writable && !(generation && pinned && generation !== pinned)) {
      return current;
    }
    const files = create({
      userId: this.userId, projectId: this.projectId, projectName, writable,
      isCurrent: () => !this.signal.aborted && this.currentFiles === files,
    });
    this.currentFiles = files;
    return files;
  }

  dispose() {
    this.lifetime.abort();
    this.currentFiles = undefined;
    this.agentClient = undefined;
  }
}
