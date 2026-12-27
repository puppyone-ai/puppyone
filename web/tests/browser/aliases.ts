import { fileURLToPath } from 'node:url';

const packagePath = (name: string) => fileURLToPath(new URL('../../packages/desktop-ui/src/' + name, import.meta.url));

// Keep the Vite harness on the same snapshot as TS, Vitest and Next.
export const desktopAliases = [
  { find: /^@puppyone\/localization(\/.*)?$/, replacement: packagePath('lib/localization') + '$1' },
  { find: '@puppyone/shared-ui/markdown-presentation-preview',
    replacement: packagePath('shared-ui/editor/markdown/MarkdownPresentationPreview.tsx') },
  { find: /^@puppyone\/shared-ui$/, replacement: packagePath('shared-ui/index.ts') },
];
