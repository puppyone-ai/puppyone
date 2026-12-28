import type { RepositoryTarget } from '@puppyone/cloud-core';
import { json } from '../cloud_access/api';

export type GitCredentialIntent = {
  readonly operationKey: string;
  readonly credential: string;
  readonly mode: 'r' | 'rw';
  readonly target: RepositoryTarget;
};

type GitCredentialIssueResult = {
  readonly id: string;
  readonly mode: 'r' | 'rw';
  readonly remote: {
    readonly url: string;
    readonly target: RepositoryTarget;
    readonly username: string;
  };
};

export function issueGitCredential(intent: GitCredentialIntent) {
  return json<GitCredentialIssueResult>(['git.issue', intent.target.project_id], {
    headers: { 'Idempotency-Key': intent.operationKey },
    body: JSON.stringify({ target: intent.target, mode: intent.mode, credential: intent.credential }),
  });
}
