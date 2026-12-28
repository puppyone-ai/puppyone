'use client';

import { createContext, useContext } from 'react';

// Supplied by the same boundary that owns the SWR cache. Hooks outside an
// authenticated workspace cannot construct a directory key.
export const QueryOwner = createContext<string | null>(null);

export function useQueryOwner() {
  return useContext(QueryOwner);
}
