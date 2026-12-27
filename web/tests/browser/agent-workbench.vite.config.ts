import { desktopAliases } from './aliases.ts';
import { defineConfig } from 'vite';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
const ports = fileURLToPath(new URL('./agent-workbench.ports.tsx', import.meta.url));
export default defineConfig({
  root,
  define: { 'process.env.NEXT_PUBLIC_API_URL': JSON.stringify('http://localhost:9090') },
  resolve: { alias: [
    ...['@/contexts/AccountProvider', '@/contexts/AgentContext', '@/contexts/OnboardingContext.tsx', '@/lib/hooks/useData', '@/client/browser/http']
      .map(find => ({ find, replacement: ports })),
    { find: '@', replacement: root },
    ...desktopAliases,
  ] },
  oxc: { jsx: { runtime: 'automatic' } },
  server: { host: '127.0.0.1', port: 4176, strictPort: true, watch: { ignored: ['**/.next*/**'] } },
});
