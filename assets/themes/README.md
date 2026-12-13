# PuppyOne themes

This is your Themes Folder. Each theme is one `.json` file here, or a folder
with a `theme.json` in it. PuppyOne reads the folder whenever its window
becomes active: save the file, switch back, and the theme paints.

## Start from a new theme

Settings → Appearance → **+** writes `custom-theme.json` into this folder,
shows it in Finder and selects it. Pressing **+** again writes
`custom-theme-2.json`, and so on. The built-in themes stay inside the app;
to start from one of them, name it in `inherits`.

## A theme file

```json
{
  "$schema": "./theme.schema.json",
  "id": "user.peach-ranch",
  "name": "Peach Ranch",
  "author": "you",
  "themes": [
    {
      "appearance": "light",
      "inherits": "default.warm",
      "palette": { "leaf": "#4f9a40", "cream": "#fffdf7" },
      "style": {
        "canvas": "cream",
        "text": "#2e3527",
        "text.muted": "#6b7262",
        "accent": "leaf"
      },
      "markdown": {
        "heading.color": "#2e3527",
        "h1.size.medium": 28,
        "inline.code.background": "#f3f1e6"
      },
      "table": {
        "header.background": "#f6f1e4"
      }
    }
  ]
}
```

- `id` — unique; Settings remembers your choice by it. Built-in ids
  (`default.…`) are taken.
- `name` — shown in Settings and in the Theme menu.
- `themes` — one theme for `light`, one for `dark`, or just one. A theme is
  offered only in the modes it has.
- `inherits` — the theme it builds on: `default.neutral`, `default.warm`,
  `default.graphite`, `default.github`, `default.newspaper`, or the id of
  another theme in this folder. Everything builds on Neutral in the end.
- `palette` — your own colour names, usable wherever a colour goes.
- `style` — the app's colours: `canvas`, `sidebar`, `text`, `text.muted`,
  `accent`, `divider`, `terminal.red`, …
- `markdown` — how Markdown documents read: colours, fonts, sizes, gaps.
  Sizes come in three, one per text size in Settings (`.small`, `.medium`,
  `.large`).
- `table` — how CSV sheets read.

Values:

- a colour is `#rgb`, `#rrggbb` or `#rrggbbaa`, or a `palette` name;
- a length is a number of pixels (`28`), or a string in `em` of the text it
  sits in (`"0.25em"`);
- padding is one to four lengths, like CSS (`"12px 14px"`);
- `"inherit"`, where a key allows it, follows the surrounding text.

There are no functions and no calculations. A key you leave out comes from
the theme you build on, and colours made from others (hover, borders,
quotes, table headers, …) follow your colours.

## Checking a theme

`theme.schema.json` in this folder lists every key and what it takes.
Editors that read `"$schema"` (VS Code, Zed and others) check and complete
your file as you type, offline.

Settings → Appearance lists what PuppyOne ignored, file by file: an unknown
key, a value of the wrong kind, an `inherits` it cannot find. The rest of the
file still counts.

## CSS themes from earlier versions

A `.css` theme found here is converted once into a `.json` file with the
same id, so your selection stays, and the CSS moves to `css-backup/`. If a
`.json` file of that name already exists, the CSS stays where it is and
Settings says so.
