'use client';

import type { AccessSurface, RepoIdentity, RepositoryTarget, RepositoryView } from '@/client/application/access/repository';
import { createContext, useContext } from 'react';


interface EntrypointBadgeMetadata {
  id: string;
  provider: string;
  direction: string;
  status: string;
  name?: string;
}

/** Product-level projection; the domain tag is never inferred from Provider. */
export type EntrypointBadge = EntrypointBadgeMetadata & {
  resourceKind: 'access';
  repositoryTarget?: RepositoryTarget;
};

export interface DataLayoutContextValue {
  nodeEndpointMap: Map<string, EntrypointBadge[]>;

  /** Project-root repository plus true scoped repository views. */
  scopes: RepositoryView[];
  /** Index of connectors by the explicit repository target discriminant. */
  connectorsByTarget: Map<string, AccessSurface[]>;
  /** Repo identity (URL + prompt_template + per-scope keys) — fetched once per project. */
  repoIdentity: RepoIdentity | undefined;
  repoIdentityLoading: boolean;
  repoIdentityError: unknown;
  mutateRepo: () => Promise<unknown>;
}

const DataLayoutContext = createContext<DataLayoutContextValue | null>(null);

export function useDataLayout() {
  const ctx = useContext(DataLayoutContext);
  if (!ctx) throw new Error('useDataLayout must be used within DataLayout');
  return ctx;
}

export { DataLayoutContext };
