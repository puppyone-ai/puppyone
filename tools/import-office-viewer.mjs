#!/usr/bin/env node
// Bundle the product's Office preview (tools/office-viewer-entry.tsx) against
// the product sources into assets/web/office-viewer.{js,css} and its three
// workers (office-*.worker.js), with a provenance receipt
// (assets/web/office-viewer.json). `--check` fails on drift.
import {bundleProductPage} from './product-web-bundle.mjs';

await bundleProductPage({
  name: 'office-viewer',
  entry: 'tools/office-viewer-entry.tsx',
  // The surface's own styles and the tokens they read. Colours are overlaid
  // by the native theme at runtime (src/editor/viewers/office.rs).
  styles: [
    'web-ui/styles/fallback-theme.generated.css',
    'web-ui/styles/tokens.css',
    'web-ui/styles/typography/foundations.css',
    'web-ui/styles/typography/locales.css',
    'web-ui/styles/typography/roles.css',
    'web-ui/shared-ui/styles/control-geometry.css',
    'web-ui/shared-ui/styles/loading-mark.css',
    'web-ui/shared-ui/styles/loading-placeholder.css',
    'web-ui/shared-ui/styles/floating-notice.css',
    'web-ui/shared-ui/styles/editor/preview-surfaces.css',
    'web-ui/shared-ui/styles/editor/media-office-preview.css',
    'web-ui/styles/tooltip.css',
  ],
  workers: {
    'office-validation.worker.js': 'web-ui/shared-ui/editor/security/officePackageValidation.worker.ts',
    'office-spreadsheet.worker.js': 'web-ui/shared-ui/editor/viewers/office/spreadsheetPreview.worker.ts',
    'office-text.worker.js': 'web-ui/shared-ui/editor/viewers/office/officeTextFallback.worker.ts',
  },
});
