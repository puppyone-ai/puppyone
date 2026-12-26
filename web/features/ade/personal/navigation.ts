import { createContext, useContext } from 'react';
import type { PersonalComputerRow } from '@/client/application/computers';
import type { Caller } from '@/client/application/personal/session';
import type { PersonalSession } from '@/client/application/personal/session';
import type { Chat, Directory, Provider } from '@/client/application/personal/directory';
import type { AdeMessageKey } from '../i18n';

export type Drawer = 'files' | 'screen' | null;
export interface PersonalWorkspaceState {
  computer: PersonalComputerRow;
  folder: PersonalComputerRow['folders'][number] | undefined;
  chooseFolder: (id: string) => void;
  client?: PersonalSession;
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
  open: (computer: PersonalComputerRow) => void;
  clear: () => void;
  unavailableCloud?: { id: string; name: string }[];
  active?: PersonalWorkspaceState;
}>({ open: () => {}, clear: () => {} });

export const usePersonal = () => useContext(PersonalNavigation);
