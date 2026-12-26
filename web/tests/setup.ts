import { readFileSync } from 'node:fs';
import { initSync } from '@/packages/client-wasm/client_core';
import { loadClient } from '@/client/bindings/runtime';
import { afterEach } from 'vitest';
import { cleanup } from '@testing-library/react';

// Run the shipped bindings, including admission and directory logic, in jsdom.
initSync({ module: new Uint8Array(readFileSync('packages/client-wasm/client_core_bg.wasm')) });
await loadClient();

afterEach(() => {
  cleanup();
  if (typeof localStorage !== 'undefined') localStorage.clear();
});
