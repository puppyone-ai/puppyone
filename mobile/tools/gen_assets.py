#!/usr/bin/env python3
"""Generates what both phone apps share from the design's sample data.

Run from anywhere: python3 mobile/tools/gen_assets.py (requires Pillow and resvg 0.46 on PATH)

Inputs:
  mobile/shared/design-data.js   the mobile design's sample data (ade-mobile v1.1 03-data.js)
  assets/agents/*                the product's Agent marks
  assets/release/puppy-app-image.png
  assets/library/file-tiles/*    the desktop's file icons
  core/workspace/src/workspace/computer_identity.rs  each Hall-of-Fame computer's real name and year, and the
                                 order a new cloud computer is offered in (CLOUD_PICKER_ORDER)
  Material Symbols (Outlined, 24 px), downloaded into mobile/tools/.cache/ms

Outputs:
  mobile/shared/sample-data.json, copied to the Android assets and the iOS bundle
  iOS: mobile/ios/Shared/Marks.xcassets (computer marks and their drawings, Agent marks, file icons) and the app icon
  Android: res/drawable (marks, Agent marks, Material Symbols), mipmap icons
"""
import json
import re
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

from PIL import Image

MOBILE = Path(__file__).resolve().parents[1]
REPO = MOBILE.parent
IOS_MARKS = MOBILE / 'ios/Shared/Marks.xcassets'
IOS_APP_ASSETS = MOBILE / 'ios/PuppyOne/App.xcassets'
RES = MOBILE / 'android/app/src/main/res'
CACHE = MOBILE / 'tools/.cache/ms'

# Material Symbols the Android app draws (Outlined; "@fill1" = the filled variant).
MATERIAL = '''search edit_square arrow_back more_vert explore terminal edit add stop@fill1 arrow_upward close check
folder@fill1 description code table expand_more expand_less chevron_right notifications logout computer dark_mode
arrow_drop_down mic pan_tool open_in_full close_fullscreen keyboard refresh bedtime cloud delete link drive_file_rename_outline
history photo_camera image attach_file content_copy restart_alt power_settings_new schedule public settings
desktop_windows laptop_mac cloud_upload check_circle error radio_button_checked radio_button_unchecked person mail
lock arrow_forward visibility undo palette storage location_on sync screenshot_monitor play_arrow'''.split()


def hall_of_fame():
    """Each shape's real name and year, and CLOUD_PICKER_ORDER, as core's ComputerShape says them."""
    src = (REPO / 'core/workspace/src/workspace/computer_identity.rs').read_text()

    def match_block(fn):
        body = re.search(rf'pub const fn {fn}\(self\)[^{{]*\{{\s*match self \{{(.*?)\n        \}}', src, re.S).group(1)
        return dict(re.findall(r'Self::(\w+) => "?([^",\n]+)"?,', body))

    ids, real, year = match_block('id'), match_block('real_name'), match_block('year')
    order = re.search(r'CLOUD_PICKER_ORDER: \[Self; \d+\] = \[(.*?)\];', src, re.S).group(1)
    picker = [ids[v] for v in re.findall(r'Self::(\w+)', order)]
    return {ids[v]: {'real': real[v], 'year': int(year[v])} for v in ids}, picker


def run_js():
    """Evaluates design-data.js in Node and returns its objects as JSON."""
    js = (MOBILE / 'shared/design-data.js').read_text()
    script = js + '''
;const out = { DEVICES: undefined, SHAPES: Object.fromEntries(Object.entries(SHAPES).map(([k, s]) => [k, { nick: s.nick, screen: s.screen || null, led: s.led || null, svg: s.draw('C') }])),
  SHAPE_ORDER, QUIET, AGENTS, MODELS, COMPS0, ORDER0, FS, CHATS0, COMMITS, CHANGES, DIFFS, BODIES };
process.stdout.write(JSON.stringify(out));'''
    return json.loads(subprocess.run(['node', '-e', script], check=True, capture_output=True, text=True).stdout)


# ---------- answers: the design's small HTML → blocks both apps render ----------
def inline(html):
    s = re.sub(r'<b>(.*?)</b>', r'**\1**', html)
    s = re.sub(r'<code>(.*?)</code>', r'`\1`', s)
    s = re.sub(r'<[^>]+>', '', s)
    return s.replace('&lt;', '<').replace('&gt;', '>').replace('&amp;', '&').strip()


def blocks(html):
    out = []
    for m in re.finditer(r'<(p|pre|h4)([^>]*)>(.*?)</\1>', html or '', re.S):
        tag, attrs, body = m.groups()
        if tag == 'pre':
            out.append({'t': 'code', 'text': body.strip('\n')})
        elif tag == 'h4':
            out.append({'t': 'h', 'text': inline(body)})
        elif 'muted' in attrs:
            out.append({'t': 'note', 'text': inline(body)})
        else:
            out.append({'t': 'p', 'text': inline(body)})
    return out


def sample_data(d, fame, picker):
    comps = d['COMPS0']
    # The user's own main computer is a Windows laptop (2026-12-09).
    comps['mac'].update(name='ThinkPad', shape='thinkpad', hw='Windows 11')
    agents = {k: {'name': v['name'], 'color': v['c'] if v['c'].startswith('#') else '#55524D', 'models': d['MODELS'][k]} for k, v in d['AGENTS'].items()}
    computers = [{'id': cid, **{k: v for k, v in comps[cid].items()}} for cid in d['ORDER0']]

    def node(n):
        o = {'n': n['n'], 'd': n.get('d', '')}
        if 'kids' in n:
            o['kids'] = [node(k) for k in n['kids']]
        else:
            o['sz'] = n.get('sz', '')
        return o

    chats = []
    for cid, c in d['CHATS0'].items():
        turns = []
        for t in c['turns']:
            turns.append({k: v for k, v in {
                'u': t['u'], 'worked': t.get('worked'), 'live': t.get('live'), 'total': t.get('total'),
                'steps': t.get('steps', []), 'a': blocks(t.get('a')), 'ask': t.get('ask'), 'tl': t.get('tl', []),
            }.items() if v is not None})
        chats.append({'id': cid, 'c': c['c'], 'f': c['f'], 'a': c['a'], 't': c['t'], 'tm': c['tm'], 'st': c['st'], 'turns': turns})

    bodies = {}
    for k, b in d['BODIES'].items():
        if b['kind'] == 'md':
            bodies[k] = {'kind': 'md', 'blocks': [{'t': 'h', 'text': inline(h)} for h in re.findall(r'<h3>(.*?)</h3>', b['html'])]
                         + blocks(b['html']) + [{'t': 'li', 'text': inline(li)} for li in re.findall(r'<li>(.*?)</li>', b['html'])]}
        else:
            bodies[k] = b
    return {
        'user': {'name': 'G', 'email': 'you@example.com'},
        'plan': {'name': 'Pro', 'used': 0.62, 'resets': 'Dec 28'},
        'agents': agents,
        'shapes': {k: {'nick': s['nick'], 'screen': s['screen'], 'led': s['led'], **fame[k]} for k, s in d['SHAPES'].items()},
        'shapeOrder': d['SHAPE_ORDER'],
        'pickerOrder': picker,
        'quietColors': d['QUIET'],
        'computers': computers,
        'fs': {cid: [node(n) for n in roots.values()] for cid, roots in d['FS'].items()},
        'chats': chats,
        'commits': d['COMMITS'],
        'changes': d['CHANGES'],
        'diffs': d['DIFFS'],
        'bodies': bodies,
    }


# ---------- SVG shapes → path data ----------
def attrs(tag):
    return dict(re.findall(r'([\w-]+)="([^"]*)"', tag))


def num(v, default=0.0):
    return float(v) if v not in (None, '') else default


def g(v):
    return f'{v:.4f}'.rstrip('0').rstrip('.')


def rect_path(a):
    x, y, w, h = num(a['x']), num(a['y']), num(a['width']), num(a['height'])
    r = min(num(a.get('rx')), w / 2, h / 2)
    if r == 0:
        return f'M{g(x)},{g(y)}h{g(w)}v{g(h)}h{g(-w)}z'
    return (f'M{g(x + r)},{g(y)}h{g(w - 2 * r)}a{g(r)},{g(r)} 0 0 1 {g(r)},{g(r)}v{g(h - 2 * r)}a{g(r)},{g(r)} 0 0 1 {g(-r)},{g(r)}'
            f'h{g(-(w - 2 * r))}a{g(r)},{g(r)} 0 0 1 {g(-r)},{g(-r)}v{g(-(h - 2 * r))}a{g(r)},{g(r)} 0 0 1 {g(r)},{g(-r)}z')


def ellipse_path(cx, cy, rx, ry):
    return f'M{g(cx - rx)},{g(cy)}a{g(rx)},{g(ry)} 0 1 0 {g(2 * rx)},0a{g(rx)},{g(ry)} 0 1 0 {g(-2 * rx)},0z'


def elements(svg):
    """Yields (role, path d, alpha, stroke) for each element; role is 'body' (the computer colour) or 'white'."""
    for tag in re.findall(r'<(?:rect|circle|ellipse|path)\b[^>]*/>', svg):
        a = attrs(tag)
        kind = tag[1:].split()[0]
        if kind == 'rect':
            d = rect_path(a)
        elif kind == 'circle':
            d = ellipse_path(num(a['cx']), num(a['cy']), num(a['r']), num(a['r']))
        elif kind == 'ellipse':
            d = ellipse_path(num(a['cx']), num(a['cy']), num(a['rx']), num(a['ry']))
        else:
            d = a['d']
        paint = a.get('fill') or a.get('stroke')
        role = 'white' if paint.upper() == '#FFFFFF' else 'body'
        stroke = None
        if 'stroke' in a:
            stroke = {'width': num(a.get('stroke-width'), 1), 'cap': a.get('stroke-linecap', 'butt')}
        yield role, d, num(a.get('opacity'), 1.0), stroke


def svg_layer(parts):
    body = []
    for d, alpha, stroke in parts:
        if stroke:
            body.append(f'<path d="{d}" fill="none" stroke="#000" stroke-width="{stroke["width"]}" stroke-linecap="{stroke["cap"]}" stroke-opacity="{alpha}"/>')
        else:
            body.append(f'<path d="{d}" fill="#000" fill-opacity="{alpha}"/>')
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{"".join(body)}</svg>\n'


def ghost_layer(body, white, screen):
    """The computer as a line drawing (a new cloud computer before it is yours): every part of its body outlined
    over a faint fill, its screen (or, without one, its face) in the same solid line, kept inside the body."""
    line = 'stroke="#000" stroke-width="0.12" stroke-linejoin="round"'
    parts = []
    for d, _alpha, stroke in body:
        parts.append(f'<path d="{d}" fill="none" {line} stroke-linecap="round"/>' if stroke
                     else f'<path d="{d}" fill="#000" fill-opacity="0.05" {line}/>')
    face_line = f'fill="none" {line}'
    if screen:
        x, y, w, h = screen
        face = [f'<rect x="{g(x)}" y="{g(y)}" width="{g(w)}" height="{g(h)}" rx="0.8" {face_line}/>']
    else:
        face = [f'<path d="{d}" {face_line}/>' for d, _a, _s in white]
    clip = ''.join(f'<path d="{d}"/>' for d, _a, stroke in body if not stroke)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">'
            f'<defs><clipPath id="body">{clip}</clipPath></defs>{"".join(parts)}<g clip-path="url(#body)">{"".join(face)}</g></svg>\n')


def vd(paths, size=24, viewport=24, translate_y=0):
    """An Android VectorDrawable from (d, fill, alpha, stroke, evenodd) tuples."""
    out = [f'<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="{size}dp" android:height="{size}dp" '
           f'android:viewportWidth="{viewport}" android:viewportHeight="{viewport}">']
    if translate_y:
        out.append(f'<group android:translateY="{translate_y}">')
    for d, fill, alpha, stroke, evenodd in paths:
        if stroke:
            cap = {'round': 'round', 'square': 'square'}.get(stroke['cap'], 'butt')
            out.append(f'<path android:pathData="{d}" android:strokeColor="{fill}" android:strokeWidth="{stroke["width"]}" '
                       f'android:strokeLineCap="{cap}" android:strokeAlpha="{alpha}"/>')
        else:
            extra = ' android:fillType="evenOdd"' if evenodd else ''
            out.append(f'<path android:pathData="{d}" android:fillColor="{fill}" android:fillAlpha="{alpha}"{extra}/>')
    if translate_y:
        out.append('</group>')
    out.append('</vector>\n')
    return '\n'.join(out)


def imageset(name, filename, data, template=False, vector=True):
    folder = IOS_MARKS / f'{name}.imageset'
    folder.mkdir(parents=True, exist_ok=True)
    (folder / filename).write_bytes(data if isinstance(data, bytes) else data.encode())
    props = {}
    if vector:
        props['preserves-vector-representation'] = True
    if template:
        props['template-rendering-intent'] = 'template'
    contents = {'images': [{'filename': filename, 'idiom': 'universal'}], 'info': {'author': 'xcode', 'version': 1}}
    if props:
        contents['properties'] = props
    (folder / 'Contents.json').write_text(json.dumps(contents, indent=2) + '\n')


def svg_to_vd_paths(svg):
    """The Agent marks' own SVGs (coloured) → VectorDrawable paths."""
    paths = []
    for tag in re.findall(r'<(?:rect|circle|ellipse|path)\b[^>]*/>', svg):
        a = attrs(tag)
        kind = tag[1:].split()[0]
        d = rect_path(a) if kind == 'rect' else ellipse_path(num(a['cx']), num(a['cy']), num(a['r']), num(a['r'])) if kind == 'circle' else a['d']
        fill = a.get('fill')
        stroke = {'width': num(a.get('stroke-width'), 1), 'cap': a.get('stroke-linecap', 'butt')} if a.get('stroke') else None
        paths.append((d, a['stroke'] if stroke else fill, 1.0, stroke, a.get('fill-rule') == 'evenodd'))
    return paths


def provider_marks():
    """Rasterize desktop artwork once for both platforms, including ACP masks and SVG filters."""
    agents = REPO / 'assets/agents'
    sources = {key: agents / f'{key}.svg' for key in ('github-copilot', 'cursor', 'gemini', 'opencode', 'pi')}
    sources.update({key: agents / f'{key}.png' for key in ('hermes', 'workbuddy')})
    for icon in sorted(agents.glob('acp/*/icon.svg')):
        sources[icon.parent.name] = icon
    # Desktop's ProviderBrandSpec uses the monochrome ChatGPT mark for Codex.
    # Keep the provider key stable and let each UI tint the shared alpha mask.
    templates = {'codex': agents / 'chatgpt-mark.svg'}
    sources.update(templates)
    for key, source in sources.items():
        dest = IOS_MARKS / f'agent-{key}.imageset'
        dest.mkdir(parents=True, exist_ok=True)
        images = []
        for dark, path in [(False, source), (True, source.with_stem(source.stem + '-dark'))]:
            if dark and (key in templates or not path.exists()):
                continue
            png = dest / ('dark.png' if dark else 'light.png')
            if path.suffix == '.svg':
                subprocess.run(['resvg', '--width', '120', str(path), str(png)], check=True)
            else:
                with Image.open(path) as image:
                    image.thumbnail((120, 120), Image.LANCZOS)
                    image.save(png)
            entry = {'filename': png.name, 'idiom': 'universal', 'scale': '3x'}
            if dark:
                entry['appearances'] = [{'appearance': 'luminosity', 'value': 'dark'}]
            images.append(entry)
            drawable = RES / ('drawable-night-nodpi' if dark else 'drawable-nodpi')
            drawable.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(png, drawable / f"agent_{key.replace('-', '_')}.png")
        contents = {'images': images, 'info': {'author': 'xcode', 'version': 1}}
        if key in templates:
            contents['properties'] = {'template-rendering-intent': 'template'}
        (dest / 'Contents.json').write_text(json.dumps(contents, indent=2) + '\n')


def main():
    # Fail before replacing any generated catalogs if the renderer is missing.
    if shutil.which('resvg') is None:
        sys.exit('Install resvg 0.46 on PATH to generate the Agent marks.')
    d = run_js()
    fame, picker = hall_of_fame()
    data = sample_data(d, fame, picker)
    text = json.dumps(data, ensure_ascii=False, indent=1)
    (MOBILE / 'shared/sample-data.json').write_text(text + '\n')
    for dest in [MOBILE / 'android/app/src/main/assets/sample-data.json', MOBILE / 'ios/PuppyOne/Resources/sample-data.json']:
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text + '\n')

    # computer marks: two template layers each (the computer's colour, then white)
    if IOS_MARKS.exists():
        shutil.rmtree(IOS_MARKS)
    IOS_MARKS.mkdir(parents=True)
    (IOS_MARKS / 'Contents.json').write_text(json.dumps({'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
    drawable = RES / 'drawable'
    drawable.mkdir(parents=True, exist_ok=True)
    for shape, s in d['SHAPES'].items():
        layers = {'body': [], 'white': []}
        for role, path, alpha, stroke in elements(s['svg']):
            layers[role].append((path, alpha, stroke))
        for role, parts in layers.items():
            imageset(f'mark-{shape}-{role}', f'{role}.svg', svg_layer(parts), template=True)
            (drawable / f'mark_{shape}_{role}.xml').write_text(vd([(p, '#FF000000', a, st, False) for p, a, st in parts]))
        imageset(f'mark-{shape}-ghost', 'ghost.svg', ghost_layer(layers['body'], layers['white'], s['screen']), template=True)

    # file icons: the desktop's, as they are (iOS only for now)
    for tile in sorted((REPO / 'assets/library/file-tiles').glob('*.svg')):
        imageset(f'file-{tile.stem}', tile.name, tile.read_text())

    # Agent marks
    provider_marks()
    agents = REPO / 'assets/agents'
    for key, file in [('puppy', 'built-in-agent.svg'), ('claude', 'claude-code.svg')]:
        svg = (agents / file).read_text()
        imageset(f'agent-{key}', file, svg)
        (drawable / f'agent_{key}.xml').write_text(vd(svg_to_vd_paths(svg)))
        if key == 'puppy':  # the status-bar icon: the same face in white (Android tints it)
            (drawable / 'ic_stat_puppy.xml').write_text(re.sub(r'#[0-9A-Fa-f]{6,8}"', '#FFFFFFFF"', vd(svg_to_vd_paths(svg))))

    # app icon: the opaque body of the desktop icon
    icon = Image.open(REPO / 'assets/release/puppy-app-image.png').convert('RGBA')
    body = icon.crop(icon.split()[3].point(lambda v: 255 if v > 200 else 0).getbbox())
    inner = body.crop((int(body.width * .04), int(body.height * .04), int(body.width * .96), int(body.height * .96)))
    bg = inner.getpixel((inner.width // 2, 6))[:3]
    full = Image.new('RGB', (1024, 1024), bg)
    full.paste(inner.resize((1024, 1024), Image.LANCZOS), (0, 0), inner.resize((1024, 1024), Image.LANCZOS))
    appicon = IOS_APP_ASSETS / 'AppIcon.appiconset'
    appicon.mkdir(parents=True, exist_ok=True)
    full.save(appicon / 'icon-1024.png')
    (appicon / 'Contents.json').write_text(json.dumps({'images': [{'filename': 'icon-1024.png', 'idiom': 'universal', 'platform': 'ios', 'size': '1024x1024'}],
                                                        'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
    (IOS_APP_ASSETS / 'Contents.json').write_text(json.dumps({'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
    # the same art as an image the sign-in screen can show
    img = IOS_APP_ASSETS / 'AppIconImage.imageset'
    img.mkdir(parents=True, exist_ok=True)
    full.resize((288, 288), Image.LANCZOS).save(img / 'icon.png')
    (img / 'Contents.json').write_text(json.dumps({'images': [{'filename': 'icon.png', 'idiom': 'universal', 'scale': '3x'}],
                                                    'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
    # Android adaptive icon: the art inside the 66 % safe zone on the icon's own background
    hexbg = '#%02X%02X%02X' % bg
    for density, px in {'mdpi': 108, 'hdpi': 162, 'xhdpi': 216, 'xxhdpi': 324, 'xxxhdpi': 432}.items():
        fg = Image.new('RGBA', (px, px), (0, 0, 0, 0))
        art = inner.resize((int(px * .7), int(px * .7)), Image.LANCZOS)
        fg.paste(art, ((px - art.width) // 2, (px - art.height) // 2), art)
        folder = RES / f'mipmap-{density}'
        folder.mkdir(parents=True, exist_ok=True)
        fg.save(folder / 'ic_launcher_foreground.png')
    (RES / 'mipmap-anydpi-v26').mkdir(parents=True, exist_ok=True)
    (RES / 'mipmap-anydpi-v26/ic_launcher.xml').write_text(
        '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '  <background android:drawable="@color/ic_launcher_background"/>\n'
        '  <foreground android:drawable="@mipmap/ic_launcher_foreground"/>\n'
        '  <monochrome android:drawable="@mipmap/ic_launcher_foreground"/>\n</adaptive-icon>\n')
    (RES / 'values').mkdir(parents=True, exist_ok=True)
    (RES / 'values/ic_launcher.xml').write_text(f'<resources>\n  <color name="ic_launcher_background">{hexbg}</color>\n</resources>\n')

    # Material Symbols → VectorDrawables
    CACHE.mkdir(parents=True, exist_ok=True)
    for spec in MATERIAL:
        name, _, var = spec.partition('@')
        var = var or 'default'
        file = CACHE / f'{name}-{var}.svg'
        if not file.exists():
            url = f'https://fonts.gstatic.com/s/i/short-term/release/materialsymbolsoutlined/{name}/{var}/24px.svg'
            try:
                file.write_bytes(urllib.request.urlopen(url, timeout=20).read())
            except Exception as e:  # noqa: BLE001
                sys.exit(f'cannot fetch Material Symbol {spec}: {e}')
        path = re.search(r'<path d="([^"]+)"', file.read_text()).group(1)
        res_name = 'ms_' + name + ('_filled' if var != 'default' else '')
        (drawable / f'{res_name}.xml').write_text(vd([(path, '#FF000000', 1.0, None, False)], viewport=960, translate_y=960))
    print('sample data:', len(data['computers']), 'computers,', len(data['chats']), 'chats;',
          len(d['SHAPES']), 'marks;', len(MATERIAL), 'Material Symbols')


if __name__ == '__main__':
    main()
