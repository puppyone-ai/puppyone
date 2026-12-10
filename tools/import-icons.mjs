// Run with: node tools/import-icons.mjs /path/to/puppyone/node_modules
// Geometry is from the same pinned Lucide package as the Electron product.
import { mkdir, writeFile, copyFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
const root = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const modules = path.resolve(process.argv[2] ?? path.join(root, 'node_modules'));
const icons = ['house', 'laptop', 'message-square', 'settings', 'circle-help', 'chevron-right', 'chevron-down', 'file-text', 'folder', 'plus', 'arrow-up', 'asterisk', 'panel-left', 'sun', 'moon', 'git-branch', 'search', 'x', 'ellipsis', 'terminal', 'cloud', 'monitor', 'type', 'list-plus', 'shield-check', 'flask-conical', 'bot', 'plug', 'folder-cog', 'user-round', 'image-plus', 'history', 'refresh-cw', 'trash-2', 'pencil', 'copy', 'scissors', 'clipboard-paste', 'copy-plus', 'folder-open', 'external-link', 'link-2', 'share-2', 'folder-plus', 'file-plus-2', 'arrow-down', 'arrow-left', 'arrow-right', 'triangle-alert', 'circle-alert', 'rotate-ccw', 'rotate-cw', 'unlink', 'check', 'loader-circle', 'chevron-up', 'chevron-left', 'forward', 'info', 'folder-input', 'folder-closed', 'file', 'image', 'paperclip', 'brain', 'sparkles', 'list-todo', 'key-round', 'download', 'circle', 'circle-slash-2', 'square-dashed', 'shield-alert', 'ellipsis-vertical', 'square-terminal', 'globe-2', 'list-tree', 'folder-search', 'wrench', 'minus', 'undo-2', 'server', 'credit-card', 'grip-vertical', 'square', 'search-code', 'file-search', 'file-pen-line', 'at-sign', 'lock-keyhole', 'workflow', 'layers', 'git-commit-horizontal', 'arrow-up-right', 'circle-check', 'circle-dot', 'list-tree', 'mouse-pointer-2', 'panel-right', 'panel-top', 'panel-bottom', 'columns-2', 'rows-2', 'hard-drive', 'cloud-off', 'arrow-down-right', 'file-warning', 'users', 'circle-pause', 'eye', 'hand', 'mail', 'list-filter', 'arrow-up-down', 'layout-grid', 'list', 'user-plus', 'message-circle', 'user-round', 'pin', 'pin-off', 'database', 'table-2', 'rows-3', 'columns-3', 'chevrons-left', 'chevrons-right', 'log-in', 'code-xml', 'highlighter', 'maximize-2', 'cpu', 'play', 'message-square-plus', 'bell', 'bell-off', 'keyboard'];
for (const name of icons) {
  // Lucide aliases re-export another file without __iconNode; import the canonical source.
  const aliases = {'circle-help': 'circle-question-mark', 'file-plus-2': 'file-plus-corner', 'globe-2': 'earth', 'file-warning': 'file-exclamation-point'};
  const sourceName = aliases[name] ?? name;
  const {__iconNode} = await import(pathToFileURL(path.join(modules, 'lucide-react/dist/esm/icons', `${sourceName}.js`)));
  const body = __iconNode.map(([tag, props]) => `<${tag} ${Object.entries(props).filter(([k])=>k!=='key').map(([k,v])=>`${k}="${v}"`).join(' ')}/>`).join('');
  const svg = stroke => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="${stroke}" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
  await writeFile(path.join(root, 'assets/icons', `${name}.svg`), svg(1.8));
  if (['house', 'settings', 'circle-help'].includes(name)) {
    await writeFile(path.join(root, 'assets/icons', `${name}-compact.svg`), svg(1.65));
  }
}
await copyFile(path.join(modules, 'lucide-react/LICENSE'), path.join(root, 'assets/icons/LICENSE'));
// Product-owned AgentEntryIcon (src/components/brand/AgentEntryIcon.tsx), same Lucide frame.
await writeFile(path.join(root, 'assets/icons', 'agent-entry.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.5h12A4.5 4.5 0 0 1 22.5 8v5.5A4.5 4.5 0 0 1 18 18h-7l-3.9 3.05a1.1 1.1 0 0 1-1.77-.98l.25-2.55A4.5 4.5 0 0 1 1.5 13.5V8A4.5 4.5 0 0 1 6 3.5Z"/></svg>\n`);
// Product-owned McpLogoIcon (src/features/cloud/components/McpLogoIcon.tsx): the
// Model Context Protocol mark, stroked in its own 180-unit frame.
await writeFile(path.join(root, 'assets/icons', 'mcp-logo.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="180" height="180" viewBox="0 0 180 180" fill="none" stroke="white" stroke-width="12" stroke-linecap="round"><path d="M18 84.8528L85.8822 16.9706C95.2548 7.59798 110.451 7.59798 119.823 16.9706C129.196 26.3431 129.196 41.5391 119.823 50.9117L68.5581 102.177"/><path d="M69.2652 101.47L119.823 50.9117C129.196 41.5391 144.392 41.5391 153.765 50.9117L154.118 51.2652C163.491 60.6378 163.491 75.8338 154.118 85.2063L92.7248 146.6C89.6006 149.724 89.6006 154.789 92.7248 157.913L105.331 170.52"/><path d="M102.853 33.9411L52.6482 84.1457C43.2756 93.5183 43.2756 108.714 52.6482 118.087C62.0208 127.459 77.2167 127.459 86.5893 118.087L136.794 67.8822"/></svg>\n`);
// Product-owned FeedbackHelpIcon (src/features/app-shell/DesktopHelpLauncher.tsx), stroke-width 1.65.
await writeFile(path.join(root, 'assets/icons', 'feedback-help.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M9.1 9.2C9.35 7.65 10.45 6.8 12 6.8C13.78 6.8 14.9 7.75 14.9 9.3C14.9 10.55 14.25 11.2 13.2 11.9C12.4 12.43 12 13 12 13.75"/><circle cx="12" cy="17" r="0.82" fill="white" stroke="none"/></svg>\n`);
// Product-owned Context Map layout icons (ContextMapViewer.tsx
// RadialLayoutIcon / CanvasLayoutIcon / LayeredLayoutIcon), 16-unit frame.
const layout = (cap, body) => `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5"${cap ? ' stroke-linecap="round"' : ''} stroke-linejoin="round">${body}</svg>\n`;
await writeFile(path.join(root, 'assets/icons', 'context-map-radial.svg'), layout(true, '<circle cx="8" cy="8" r="1.45"/><path d="M8 6.55V3.7M9.28 8.72l2.5 1.45M6.72 8.72l-2.5 1.45"/><circle cx="8" cy="2.45" r="1.15"/><circle cx="13" cy="10.9" r="1.15"/><circle cx="3" cy="10.9" r="1.15"/>'));
await writeFile(path.join(root, 'assets/icons', 'context-map-canvas.svg'), layout(false, '<rect x="2" y="2" width="4.5" height="4.5" rx="0.8"/><rect x="9.5" y="2" width="4.5" height="4.5" rx="0.8"/><rect x="2" y="9.5" width="4.5" height="4.5" rx="0.8"/><rect x="9.5" y="9.5" width="4.5" height="4.5" rx="0.8"/>'));
await writeFile(path.join(root, 'assets/icons', 'context-map-layered.svg'), layout(true, '<rect x="6.25" y="1.5" width="3.5" height="3" rx="0.7"/><path d="M8 4.5v3H3.5v2.25M8 7.5h4.5v2.25"/><rect x="1.75" y="9.75" width="3.5" height="3" rx="0.7"/><rect x="10.75" y="9.75" width="3.5" height="3" rx="0.7"/>'));
// Product-owned TextEditorFrame mode icons (src/shared-ui/editor/viewers/shared/TextEditorFrame.tsx).
const frame = body => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
await writeFile(path.join(root, 'assets/icons', 'editor-mode-edit.svg'), frame('<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z"/>'));
await writeFile(path.join(root, 'assets/icons', 'editor-mode-source.svg'), frame('<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>'));
await writeFile(path.join(root, 'assets/icons', 'editor-mode-preview.svg'), frame('<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>'));
// Product-owned TreeDisclosureMarker (src/shared-ui/data/ExplorerTree.tsx): a
// 12-unit chevron at stroke 1.6; the open state is the same path turned 90°.
const disclosure = d => `<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></svg>\n`;
await writeFile(path.join(root, 'assets/icons', 'tree-disclosure.svg'), disclosure('M4 2.5 7.5 6 4 9.5'));
await writeFile(path.join(root, 'assets/icons', 'tree-disclosure-open.svg'), disclosure('M9.5 4 6 7.5 2.5 4'));
// Product-owned right drawer expand/collapse double chevrons (1.65 stroke, tighter optical pitch).
const drawerChevron = body => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
await writeFile(path.join(root, 'assets/icons', 'sidebar-drawer-expand.svg'), drawerChevron('<path d="M11.5 7.25 6.75 12l4.75 4.75"/><path d="M17.25 7.25 12.5 12l4.75 4.75"/>'));
await writeFile(path.join(root, 'assets/icons', 'sidebar-drawer-collapse.svg'), drawerChevron('<path d="M6.75 7.25 11.5 12l-4.75 4.75"/><path d="M12.5 7.25 17.25 12l-4.75 4.75"/>'));
// Chromium's checkbox check (native_theme_base.cc): from (0.2, 0.5) down to
// (0.4, 0.7) and up to (0.8, 0.2) of the box, stroked at 16% of its height.
await writeFile(path.join(root, 'assets/icons', 'native-check.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="butt" stroke-linejoin="miter"><path d="M2 5 4 7 8 2"/></svg>\n`);
// Chromium's <summary> markers (disclosure-closed / -open) at 12px: a solid
// 7×8 triangle pointing right, or 8×7 pointing down.
await writeFile(path.join(root, 'assets/icons', 'details-closed.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="7" height="8" viewBox="0 0 7 8" fill="white"><path d="M0 0 7 4 0 8Z"/></svg>\n`);
await writeFile(path.join(root, 'assets/icons', 'details-open.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="8" height="7" viewBox="0 0 8 7" fill="white"><path d="M0 0H8L4 7Z"/></svg>\n`);
// Product-owned `po-overflow-dots--vertical`: three 2px squares, 2px apart.
await writeFile(path.join(root, 'assets/icons', 'overflow-dots.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10" fill="white"><rect x="4" y="0" width="2" height="2"/><rect x="4" y="4" width="2" height="2"/><rect x="4" y="8" width="2" height="2"/></svg>\n`);
// Product-owned discovery spinner (.desktop-terminal-launcher-discovery-spinner):
// an 11px ring with a 1.5px border whose top edge carries the current colour.
await writeFile(path.join(root, 'assets/icons', 'spinner-track.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="11" height="11" viewBox="0 0 11 11" fill="none" stroke="white" stroke-width="1.5"><circle cx="5.5" cy="5.5" r="4.75"/></svg>\n`);
await writeFile(path.join(root, 'assets/icons', 'spinner-arc.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="11" height="11" viewBox="0 0 11 11" fill="none" stroke="white" stroke-width="1.5"><path d="M2.141 2.141A4.75 4.75 0 0 1 8.859 2.141"/></svg>\n`);
// VersionControlIcon (source-control): the product's Changes glyph.
await writeFile(path.join(root, 'assets/icons', 'version-control.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="5" cy="6" r="3"/><path d="M5 9v12"/><circle cx="19" cy="18" r="3"/><path d="m15 9-3-3 3-3"/><path d="M12 6h5a2 2 0 0 1 2 2v7"/></svg>\n`);
// EditorSaveButton's own glyphs (SaveDiskIcon, CheckIcon, AlertIcon).
await writeFile(path.join(root, 'assets/icons', 'editor-save.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"/><polyline points="17 21 17 13 7 13 7 21"/><polyline points="7 3 7 8 15 8"/></svg>\n`);
await writeFile(path.join(root, 'assets/icons', 'editor-save-check.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>\n`);
await writeFile(path.join(root, 'assets/icons', 'editor-save-alert.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>\n`);
// The Markdown block-drag grip (blockDragOverlay.ts `createGrip`): six 1.2px
// dots in an 8×13 box.
await writeFile(path.join(root, 'assets/icons', 'block-drag-grip.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="8" height="13" viewBox="0 0 8 13" fill="white"><circle cx="1.5" cy="1.5" r="1.2"/><circle cx="1.5" cy="6.5" r="1.2"/><circle cx="1.5" cy="11.5" r="1.2"/><circle cx="6.5" cy="1.5" r="1.2"/><circle cx="6.5" cy="6.5" r="1.2"/><circle cx="6.5" cy="11.5" r="1.2"/></svg>\n`);
// DesktopDialogCloseButton: its own 16-unit cross, drawn into a 12px box.
await writeFile(path.join(root, 'assets/icons', 'dialog-close.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.75" stroke-linecap="round"><path d="M5 5L11 11M11 5L5 11"/></svg>\n`);
// Chromium's `resize: vertical` grip (the Files pattern textarea), traced in
// device pixels at 2x: a 1px shadow pair (x+y=14, x+y=22) and, in dark
// schemes, a 1.4px highlight pair two pixels further out.
await writeFile(path.join(root, 'assets/icons', 'textarea-resizer.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1"><path d="M14 0L0 14M14 8L8 14"/></svg>\n`);
await writeFile(path.join(root, 'assets/icons', 'textarea-resizer-highlight.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4"><path d="M16 0L0 16M16 8L8 16"/></svg>\n`);
// Product-owned AgentToolGlyph frames (src/features/desktop-agent/ui/activity/AgentToolGlyph.tsx):
// 18-unit paths drawn at 16px with a non-scaling 1.8px stroke (2.025 units).
{
  const glyph = body => `<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="white" stroke-width="2.025" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
  const parts = {"agent-glyph-search": "<circle cx=\"7.25\" cy=\"7.25\" r=\"4.25\"/><path d=\"m10.45 10.45 4 4\"/>", "agent-glyph-read": "<path d=\"M4 2.5h6.25L14 6.25V15.5H4z\"/><path d=\"M10.25 2.5v3.75H14\"/><path d=\"M6.25 9h5.5M6.25 12h4.25\"/>", "agent-glyph-read-scan": "<path d=\"M5.75 8h6.5\"/>", "agent-glyph-edit-base": "<path d=\"M3.25 15h5.2\"/>", "agent-glyph-write-base": "<path d=\"M3.25 3h6.5M3.25 6h4.5\"/>", "agent-glyph-ink": "<path d=\"M3.5 14.25c1.6-.15 3.15-.55 4.55-1.2\"/>", "agent-glyph-pen": "<path d=\"m5.25 12.5.65-2.65 6.7-6.7 2.25 2.25-6.7 6.7z\"/><path d=\"m11.45 4.3 2.25 2.25\"/>"};
  parts['agent-glyph-edit'] = parts['agent-glyph-edit-base'] + parts['agent-glyph-ink'] + parts['agent-glyph-pen'];
  parts['agent-glyph-write'] = parts['agent-glyph-write-base'] + parts['agent-glyph-ink'] + parts['agent-glyph-pen'];
  for (const [name, body] of Object.entries(parts)) await writeFile(path.join(root, 'assets/icons', `${name}.svg`), glyph(body));
}
// Product-owned editable-table menu icons (src/shared-ui/editor/table/editableTableMenuIcons.ts,
// drawn by EditableTableMenuIcon.tsx at stroke-width 1.75).
{
  const { readFile } = await import('node:fs/promises');
  const product = path.resolve(modules, '..');
  const source = await readFile(path.join(product, 'src/shared-ui/editor/table/editableTableMenuIcons.ts'), 'utf8');
  const table = body => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
  for (const [, name, paths] of source.matchAll(/^\s*"?([a-z-]+)"?: icon\(((?:path\("[^"]*"\)(?:, )?)+)\),$/gm)) {
    const body = [...paths.matchAll(/path\("([^"]*)"\)/g)].map(([, d]) => `<path d="${d}"/>`).join('');
    await writeFile(path.join(root, 'assets/icons', `table-${name}.svg`), table(body));
  }
}
// Product-owned Markdown selection toolbar icons
// (src/shared-ui/editor/markdown/core/interaction/selection-toolbar/selectionToolbarDom.ts
// ICONS / blockIcon), 24-unit frame at stroke 1.7. The heading icon's level
// digit is drawn as text beside it.
const selectionToolbar = [
  ['md-format-strong', ['M6 12h8a4 4 0 0 1 0 8H6V4h7a4 4 0 0 1 0 8']],
  ['md-format-emphasis', ['M19 4h-9M14 20H5M15 4 9 20']],
  ['md-format-underline', ['M6 3v7a6 6 0 0 0 12 0V3M4 21h16']],
  ['md-format-strike', ['M17 5c-1-1-3-2-5-2-3 0-5 2-5 4 0 2 2 3 5 4M4 12h16M7 18c1 2 3 3 5 3 3 0 5-2 5-4 0-1-.4-2-1-2.5']],
  ['md-format-inline-code', ['m8 7-5 5 5 5m8-10 5 5-5 5M14 4l-4 16']],
  ['md-format-highlight', ['m9 11 6 6M6 14l4-4 8-8 4 4-8 8-4 4-4-4Zm0 0-3 3v3h3l4-4M3 22h7']],
  ['md-format-link', ['M10 13a5 5 0 0 0 7 .5l3-3a5 5 0 0 0-7-7l-2 2M14 11a5 5 0 0 0-7-.5l-3 3a5 5 0 0 0 7 7l2-2']],
  ['md-block-paragraph', ['M13 4H9a5 5 0 0 0 0 10h4M13 4v17M18 4v17M10 4h11']],
  ['md-block-quote', ['M3 4h7v8H7c0 4-2 6-4 7M14 4h7v8h-3c0 4-2 6-4 7']],
  ['md-block-bullet-list', ['M9 5h12M9 12h12M9 19h12M3 5h.01M3 12h.01M3 19h.01']],
  ['md-block-ordered-list', ['M10 5h11M10 12h11M10 19h11M3 3h1v6M2 14c0-3 5-3 5 0 0 2-5 3-5 6h5']],
  ['md-block-task-list', ['m2 5 2 2 3-4M10 5h11m-19 7 2 2 3-4M10 12h11m-19 7 2 2 3-4M10 19h11']],
  ['md-block-heading', ['M3 5v14M13 5v14M3 12h10']],
  ['md-menu-check', ['m5 12 4 4L19 6']]
];
for (const [name, paths] of selectionToolbar) {
  await writeFile(path.join(root, 'assets/icons', `${name}.svg`), `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">${paths.map(d => `<path d="${d}"/>`).join('')}</svg>\n`);
}
