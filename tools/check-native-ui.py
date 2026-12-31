#!/usr/bin/env python3
"""Exercise the installed native UI path with a dev-capture application and SDK.

Only temporary, self-authored Rust fixtures run. The subprocesses start outside
the checkout, with a clean profile. No secrets or personal styles are needed.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

BANNER = """use po_ui_templates::native::prelude::*;
pub fn view(ui: &mut Ui) -> impl IntoElement {
    div().flex().flex_col().size_full()
        .child(div().bg(rgb(0x35ddbf)).p_3().text_color(rgb(0x101010))
            .child("NATIVE GPUI | SINGLE FILE"))
        .child(div().flex_1().min_h_0().child(ui.workbench()))
}
"""
BUBBLE = """use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    user_message()
        .child(message_body().px(px(19.)).py(px(14.)).rounded(px(0.)))
        .child(message_actions())
}
"""
VISUALS = """use po_ui_templates::visuals::*;
pub fn visuals(dark: bool) -> Visuals {
    let mut v = Visuals::for_mode(dark);
    v.chat.bubble_fraction = 0.24;
    v.chat.top = 72.;
    v.tools.step_font = 16.;
    v
}
"""
EXIT = """use po_ui_templates::native::prelude::*;
pub fn view(_: &mut Ui) -> impl IntoElement {
    std::process::exit(23);
    div()
}
"""


def check_card_and_tile(png, scale, edge, centre, *, overview=False):
    # The chat fixture selects a conversation and the local computer.
    # Inspect actual paint, including the glyphs on an inherited native row.
    from PIL import Image
    with Image.open(png) as image:
        # The separate computer row and the offline notice can push the
        # selected session below the fold of the former 240pt test crop.
        sidebar = image.convert("RGB").crop((0, 0, round(250 * scale), image.height))
    def pixels(region, matches):
        for y in range(region.height):
            for x in range(region.width):
                if matches(*region.getpixel((x, y))):
                    yield x, y

    ink = list(pixels(sidebar, lambda r, g, b: r > 205 and g < 60 and b > 205))
    if not overview:
        if len(ink) < 25:
            raise RuntimeError(f'{png.name}: missing selected title colour')
        xs, ys = zip(*ink)
        if max(xs) - min(xs) < 35 * scale or max(ys) - min(ys) > 24 * scale:
            raise RuntimeError(f'{png.name}: expected a single line of selected title glyphs')
    # Only the selected tile has this fill. Home, computer and add share
    # the frame and exactly one of them must be selected.
    grid = sidebar.crop((0, 0, sidebar.width, round(105 * scale)))
    fill = list(pixels(grid, lambda r, g, b: r < 40 and g > 220 and b < 40))
    if not fill:
        raise RuntimeError(f'{png.name}: missing selected tile paint')
    xs, ys = zip(*fill)
    width = (max(xs) + 1 - min(xs)) / scale
    height = (max(ys) + 1 - min(ys)) / scale
    middle = min(xs) / scale + width / 2
    if max(abs(width - edge), abs(height - edge), abs(middle - centre)) > 1:
        raise RuntimeError(f'{png.name}: wrong tile dimensions or centre: {width}×{height}, {middle}')


def check(binary, output, profile, verify_pixels):
    appearance = profile / 'PuppyOne Appearance'
    styles = appearance / 'styles'
    draft = styles / 'my-style'
    draft.mkdir(parents=True)
    spoof = appearance / 'ui-templates/default/manifest.json'
    spoof.parent.mkdir(parents=True)
    spoof.write_text('invalid package must be ignored')
    # A source file with an official ID must never be executed on startup.
    official = styles / 'default/native.rs'
    official.parent.mkdir()
    official.write_text(EXIT)
    output.mkdir(parents=True, exist_ok=True)

    def capture(name, style=None, failure=None, mode='dark', drawer=False, expected_width=None,
                overview=False, saved=None, grid=False):
        png = profile / f'{name}.png'
        env = {k: v for k, v in os.environ.items() if not k.startswith('PUPPYONE_')}
        env.update(PUPPYONE_RUST_DATA_DIR=str(profile), PUPPYONE_APPEARANCE_DIR=str(appearance),
                   PUPPYONE_SCREENSHOT_OFFSCREEN='1', PUPPYONE_SCREENSHOT=str(png),
                   PUPPYONE_THEME=mode, PUPPYONE_WIDTH='1200', PUPPYONE_HEIGHT='760',
                   PUPPYONE_CAPTURE_SCENARIO='view:agent;preset-fixture;chat-fixture;wait:1100')
        if expected_width is not None:
            # location-fixture opens ~/code/puppyone. Keep that directory out
            # of the real home and preserve rustup discovery for the compiler.
            home = profile / 'home'
            (home / 'code' / 'puppyone').mkdir(parents=True, exist_ok=True)
            env.setdefault('RUSTUP_HOME', str(Path.home() / '.rustup'))
            env.setdefault('CARGO_HOME', str(Path.home() / '.cargo'))
            env.update(HOME=str(home), USERPROFILE=str(home))
            env['PUPPYONE_CAPTURE_SCENARIO'] = ('view:agent;preset-fixture;chat-fixture;'
                'location-fixture;move:-1,-1;wait:1150')
        if grid or overview:
            home = 'overview-fixture;' if overview else ''
            env['PUPPYONE_CAPTURE_SCENARIO'] = ('view:agent;style-grid;preset-fixture;chat-fixture;'
                f'{home}move:-1,-1;wait:1150')
        if drawer:
            env['PUPPYONE_CAPTURE_SCENARIO'] = ('view:agent;preset-fixture;chat-fixture;'
                'show-context-drawer;wait:1150' + ';wait:0' * 12)
        if saved:
            env['PUPPYONE_CAPTURE_SAVED'] = saved
        args = [binary] + (['--capture-trusted-ui', style] if style else [])
        run = subprocess.run(args, cwd=profile, env=env, capture_output=True, timeout=240)
        if failure:
            diagnostic = run.stderr.decode(errors='replace')
            if run.returncode != 1 or png.exists() or failure not in diagnostic:
                raise RuntimeError(f'{name} failed unexpectedly ({run.returncode}) {diagnostic[-1200:]}')
        else:
            if run.returncode or not png.is_file():
                raise RuntimeError(f'{name} failed ({run.returncode})\n{run.stderr.decode(errors="replace")[-1800:]}')
            meta = png.with_suffix('.json')
            bounds = json.loads(meta.read_text())
            if bounds['framework'] != 'GPUI' or bounds['dark'] != (mode == 'dark') or bounds['editor'][2] <= 0:
                raise RuntimeError(f'Invalid frame for {name}: {bounds}')
            if expected_width is not None and bounds['explorer'][2] != expected_width:
                raise RuntimeError(f'{name}: expected sidebar {expected_width}, got {bounds["explorer"]}')
            if expected_width is not None and verify_pixels:
                # A project error dialog dims the sidebar even if the bounds match.
                from PIL import Image
                with Image.open(png) as frame:
                    left = frame.crop((0, 0, round(expected_width * bounds['pixelsPerPoint']), frame.height))
                    low, high = left.convert('L').getextrema()
                    if high - low < 120:
                        raise RuntimeError(f'{name}: expected a visible sidebar')
            if overview and not bounds['overview']:
                raise RuntimeError(f'Home was not opened: {bounds}')
            if drawer and bounds['auxiliary'][2] <= 0:
                raise RuntimeError(f'Drawer was not opened: {bounds}')
            for path in (png, meta):
                shutil.copy2(path, output / path.name)
        if name not in ('native-card', 'split-card', 'native-card-home', 'split-card-home'):
            print('PASS', name, flush=True)
        if not failure:
            return png, bounds['pixelsPerPoint']

    capture('official-with-name-collision')
    if official.read_text() != EXIT or len(list(styles.iterdir())) < 13:
        raise RuntimeError('Lost an author edit or missing reference styles')
    entry = draft / 'native.rs'
    entry.write_text(BANNER)
    capture('single-file', 'my-style')
    # Across two fresh app processes a personal card must use its approved
    # binary, even if the live editor now contains a broken native view.
    personal = styles / 'creative-fixture'
    session = appearance / 'creative' / personal.name
    personal.mkdir()
    session.mkdir(parents=True)
    record = session / 'session.json'
    record.write_text(json.dumps(dict(base='default', name='', original='', native=False)))
    (personal / 'native.rs').write_text(BANNER)
    capture('published', personal.name, saved='save')
    (personal / 'native.rs').write_text('compile_error!("must not read the editing directory");')
    capture('reopened', personal.name, saved='open')
    if verify_pixels:
        from PIL import Image
        for name in ('published', 'reopened'):
            with Image.open(output / (name + '.png')) as frame:
                if frame.convert('RGB').getpixel((frame.width // 2, 8)) != (53, 221, 191):
                    raise RuntimeError(f'{name}: missing native GPUI banner')
    snapshot = session / json.loads(record.read_text())['generation']
    (snapshot / 'native.rs').write_text(EXIT)
    capture('changed-snapshot', personal.name, saved='open', failure='Saved build requires approval')
    picker = draft / 'canvas.rs'
    picker.write_text('use po_ui_templates::theme::Swatches;\n'
                      'pub const LIGHT: Swatches = [Some(0xfff0faff), None, None, None, None, None];\n'
                      'pub const DARK: Swatches = [Some(0x240038ff), None, None, None, None, None];\n')
    capture('creative-swatches', 'my-style')
    if (output / 'creative-swatches.png').read_bytes() == (output / 'single-file.png').read_bytes():
        raise RuntimeError('Creative colour override did not affect the rendered native window')
    picker.unlink()
    # Default was deliberately pre-populated above and must remain untouched.
    guide = (styles / 'board/AGENTS.md').read_text()
    entry.write_text(guide.split(chr(96) * 3 + 'rust', 1)[1].split(chr(96) * 3, 1)[0])
    capture('guide', 'my-style')
    capture('guide-drawer', 'my-style', drawer=True)
    entry.write_text('compile_error!("intentional syntax error");')
    capture('compile-failure', 'my-style', failure='intentional syntax error')
    entry.write_text(EXIT)
    capture('child-exit', 'my-style', failure='23')
    entry.unlink()
    if verify_pixels:
        # Native regions must work independently of a main.rs or native.rs root.
        regions = draft / 'native'
        regions.mkdir()
        header = regions / 'pane_header.rs'
        header.write_text('''use po_ui_templates::native::prelude::*;
pub fn view(ui: &mut PaneHeaderUi) -> impl IntoElement {
    let name = ui.title_view.take().unwrap().text_color(rgb(0xff00ff));
    let mark = ui.mark_with(rgb(0x00ff00));
    assert!(ui.mark().is_none());
    div().flex().flex_1().min_w_0().h_full().items_center()
        .children(ui.caption(name)).children(mark).children(ui.actions.take())
}
''')
        for mode in ['light', 'dark']:
            png, scale = capture('native-header-' + mode, 'my-style', mode=mode)
            from PIL import Image
            with Image.open(png) as image:
                bar = image.convert('RGB').crop((round(294 * scale), 0, image.width, round(56 * scale)))
            pixels = bar.get_flattened_data() if hasattr(bar, 'get_flattened_data') else bar.getdata()
            title = [i % bar.width for i, (r, g, b) in enumerate(pixels) if r > 210 and g < 55 and b > 210]
            mark = [i % bar.width for i, (r, g, b) in enumerate(pixels) if r < 55 and g > 210 and b < 55]
            if len(title) < 10 or len(mark) < 5 or max(title) >= min(mark):
                raise RuntimeError(f'{mode}: native title/mark did not paint separately in reverse order: {len(title)}, {len(mark)}')
        header.unlink()
        regions.rmdir()
    metrics = draft / 'visuals.rs'
    metrics.write_text(VISUALS)
    capture('visuals-only', 'my-style')
    if (output / 'visuals-only.png').read_bytes() == (output / 'official-with-name-collision.png').read_bytes():
        raise RuntimeError('Changing visual metrics did not affect the frame')
    # Invalid light mode must also prevent publishing a dark preview.
    metrics.write_text(VISUALS.replace('0.24', 'if dark { 0.24 } else { 2. }'))
    capture('invalid-visuals', 'my-style', failure='Invalid chat, sidebar or grid metrics')
    metrics.unlink()
    roles = draft / 'components.rs'
    roles.write_text('''use po_ui_templates::visuals::*;
pub fn components(v: &Visuals, dark: bool) -> Components {
    let mut c = Components::for_mode(v, dark);
    c.header_height = 60.;
    c.tile_center = 42.;
    c
}
''')
    capture('components-only', 'my-style')
    if verify_pixels:
        parts = draft / 'agent_sidebar/components'
        parts.mkdir(parents=True)
        card, tile = parts / 'chat_card.rs', parts / 'computer_tile.rs'
        head = '''use po_ui_templates::surface::*;
use gpui_kit::{Styled, rgb, px};
pub fn view() -> Widget {
'''
        metrics.write_text(VISUALS.replace('    v\n', '    v.sidebar.tile_size = 40.;\n    v\n'))
        grid = parts.parent / 'computer_grid.rs'
        for layout, mode, width, body, size in [
            ('native-card', 'dark', 40, '.child(card_body())', ''),
            ('split-card', 'light', 32, '.child(agent_icon()).child(chat_title())', '.size(px(32.))'),
        ]:
            tile.write_text(head + 'computer_tile()' + size +
                            '.selected_bg(rgb(0x00ff00)).child(computer_icon())\n}')
            card.write_text(head + 'chat_card().selected_text_color(rgb(0xff00ff))' + body + '\n}')
            if not grid.exists():
                # An inherited Default grid lives beside the native window
                # controls. The first button must fit the compact title bar.
                png, scale = capture('titlebar-card', 'my-style', mode=mode, grid=True)
                check_card_and_tile(png, scale, 28, 106 if sys.platform == 'darwin' else 32)
                # An explicit grid owns its placement and size. Use the SDK
                # with the exact same picker, outside the title bar.
                grid.write_text('''use gpui_kit::{Styled, px};
use po_ui_templates::sidebar::*;
pub fn view() -> Sidebar {
    sidebar().flex().flex_col()
        .child(computer_grid().gap(px(4.)))
        .child(machine_header().group_by_path().h(px(32.)).trailing([NewChat]))
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(account_footer())
}
''')
            png, scale = capture(layout, 'my-style', mode=mode, grid=True)
            # Home is gated in regular sessions, so the computer is first.
            check_card_and_tile(png, scale, width, 42)
            print('PASS', layout, flush=True)
            home = layout + '-home'
            png, scale = capture(home, 'my-style', mode=mode, overview=True)
            check_card_and_tile(png, scale, width, 42, overview=True)
            print('PASS', home, flush=True)
        for path in (card, tile, grid, metrics):
            path.unlink()
    roles.write_text(roles.read_text().replace('60.', 'if dark { 60. } else { f32::NAN }'))
    capture('invalid-components', 'my-style', failure='Invalid header, tile centre or inset')
    # The legacy function above and the grouped return type below must work
    # in the same package with only the installed compiler metadata.
    roles.write_text("""use po_ui_templates::visuals::*;
pub fn components(v: &Visuals, dark: bool) -> ComponentStyles {
    let mut c = ComponentStyles::for_mode(v, dark);
    c.path_heading.height = if dark { 24. } else { 96. };
    c.path_heading.margin_top = if dark { 0. } else { 96. };
    c.sidebar.width = Some(if dark { 260. } else { 420. });
    c.computer_tile.size = if dark { 28. } else { 44. };
    c.computer_tile.badges = dark;
    c
}
""")
    capture('grouped-compact', 'my-style', expected_width=260)
    capture('grouped-spacious', 'my-style', mode='light', expected_width=420)
    roles.write_text(roles.read_text().replace('margin_top = if dark { 0. } else { 96. }',
                                               'margin_top = if dark { 0. } else { f32::NAN }'))
    capture('invalid-heading', 'my-style', failure='Invalid path_heading geometry')
    roles.unlink()
    (draft / 'chat').mkdir()
    (draft / 'chat/user_message.rs').write_text(BUBBLE)
    capture('single-bubble', 'my-style', mode='light')
    (draft / 'theme.rs').write_text("pub fn theme( {")
    capture('parse-error', 'my-style', failure='theme.rs')
    (draft / 'theme.rs').unlink()
    (draft / 'Cargo.toml').touch()
    capture('cargo-file-rejected', 'my-style', failure='unsupported template entry')
    capture('bundled-reference-as-source', 'board')
    capture('official-after-restart')
    if list((appearance / 'ui-templates').rglob('*.json')) != [spoof] or not spoof.read_text().startswith('invalid'):
        raise RuntimeError('Legacy installation was modified')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--verify-pixels', action='store_true', help='Verify GPUI glyphs and tile dimensions with Pillow')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='puppyone developer test ') as tmp:
        check(args.binary.resolve(strict=True), args.output.resolve(), Path(tmp), args.verify_pixels)
