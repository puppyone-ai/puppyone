import { currentLogin } from '../../bindings/loginLease';
import { createCloudWorkspaceFiles } from './workspace';
import { createCloudWorkspaceSession } from './session';

export type { CloudWorkspaceOpeningPhase } from './session';
export type { CloudWorkspaceFiles } from './workspace';

/** The editor and drawer share one pinned generation. Consumers can inspect
 * progress and work with files, but cannot issue generic workspace commands. */
export function projectFiles(userId: string, projectId: string, isCurrent: () => boolean) {
  const login = currentLogin();
  const assertCurrent = () => {
    login.throwIfAborted();
    if (!isCurrent()) throw new Error('Cloud workspace session changed. Reopen the Cloud workspace.');
  };
  const session = createCloudWorkspaceSession({
    userId, projectId, assertCurrent, onRequestFailed: () => files.invalidate(),
  });
  const files = createCloudWorkspaceFiles(session, assertCurrent);
  return {
    files, assertCurrent, resume: session.resume,
    openingPhase: session.openingPhase,
    workspaceState: session.workspaceState,
    pinnedGeneration: () => session.current()?.generation ?? null,
  };
}
