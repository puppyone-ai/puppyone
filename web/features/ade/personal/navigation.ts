import { createContext } from 'react';
import type { PersonalHost } from '../store/personalHosts';

export const OpenPersonal = createContext<(host: PersonalHost) => void>(() => {});
