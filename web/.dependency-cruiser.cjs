module.exports = {
  forbidden: [
    {
      // The vendored Desktop UI keeps Electron's own import cycles: it is never
      // edited here (desktop-ui:check), so they are fixed upstream or not at all.
      name: 'no-circular', severity: 'error',
      from: { pathNot: '^web/packages/desktop-ui/(src|shared|locales)/' }, to: { circular: true },
    },
    {
      name: 'lib-no-application', severity: 'error',
      from: { path: '^web/lib/' },
      to: { path: '^web/(components|contexts|features|app)/' },
    },
    {
      name: 'components-no-features', severity: 'error',
      from: { path: '^web/components/' }, to: { path: '^web/features/' },
    },
    {
      name: 'features-no-routes', severity: 'error',
      from: { path: '^web/features/' }, to: { path: '^web/app/' },
    },
    {
      name: 'packages-no-application', severity: 'error',
      from: { path: '^(web/(shared-ui|packages)/|packages/)' },
      to: { path: '^web/', pathNot: '^web/(shared-ui|packages|node_modules)/' },
    },
    {
      name: 'no-unresolved-local', severity: 'error', from: {},
      to: { couldNotResolve: true, path: '^(\\.|@/|@puppyone/|web/|packages/)' },
    },
  ],
  options: {
    doNotFollow: { path: '(^|/)node_modules/' },
    exclude: { path: '(^|/)(\\.next[^/]*|dist|out|coverage)/|(^|/)next-env\\.d\\.ts$' },
    tsPreCompilationDeps: true,
    tsConfig: { fileName: require('node:path').join(__dirname, 'tsconfig.dependencies.json') },
    enhancedResolveOptions: {
      exportsFields: ['exports'],
      conditionNames: ['import', 'require', 'node', 'default'],
      mainFields: ['module', 'main', 'types'],
    },
  },
};
