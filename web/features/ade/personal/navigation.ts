import { createContext, useContext } from 'react';
import type { PersonalComputerRow } from '@/client/application/computers';
import type { Caller } from '@/client/cloud_access/computerIdentity';
import type { HostConnection } from './connection';
import type { Chat, Directory, Provider } from './directory';
import type { AdeMessageKey } from '../i18n';

export type Drawer = 'files' | 'screen' | null;
export interface HostWorkspace {
  host: PersonalComputerRow;
  folder: PersonalComputerRow['folders'][number] | undefined;
  chooseFolder: (id: string) => void;
  client?: HostConnection;
  reconnecting?: boolean;
  caller?: Caller;
  error?: AdeMessageKey;
  directory?: Directory;
  offlineSessions?: Chat[];
  drafts: Map<string, string>;
  listError: boolean;
  providers: Provider[];
  loadingProviders: boolean;
  providerError?: AdeMessageKey;
  refreshProviders: () => void;
  selected?: Chat;
  select: (chat: Chat) => void;
  refresh: () => void;
  reconnect: () => void;
  drawer: Drawer;
  reveal: (drawer: Drawer) => void;
}

export const PersonalNavigation = createContext<{
  open: (host: PersonalComputerRow) => void;
  clear: () => void;
  unavailableCloud?: { id: string; name: string }[];
  active?: HostWorkspace;
}>({ open: () => {}, clear: () => {} });

export const usePersonal = () => useContext(PersonalNavigation);
