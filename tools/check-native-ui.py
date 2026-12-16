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


def check(binary, output, profile):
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

    def capture(name, style=None, failure=None, mode='dark', drawer=False):
        png = profile / f'{name}.png'
        env = {k: v for k, v in os.environ.items() if not k.startswith('PUPPYONE_')}
        env.update(PUPPYONE_RUST_DATA_DIR=str(profile), PUPPYONE_APPEARANCE_DIR=str(appearance),
                   PUPPYONE_SCREENSHOT_OFFSCREEN='1', PUPPYONE_SCREENSHOT=str(png),
                   PUPPYONE_THEME=mode, PUPPYONE_WIDTH='1200', PUPPYONE_HEIGHT='760',
                   PUPPYONE_CAPTURE_SCENARIO='view:agent;preset-fixture;chat-fixture;wait:1100')
        if drawer:
            env['PUPPYONE_CAPTURE_SCENARIO'] = ('view:agent;preset-fixture;chat-fixture;'
                'show-context-drawer;wait:1150' + ';wait:0' * 12)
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
            if drawer and bounds['auxiliary'][2] <= 0:
                raise RuntimeError(f'Drawer was not opened: {bounds}')
            for path in (png, meta):
                shutil.copy2(path, output / path.name)
        print('PASS', name, flush=True)

    capture('official-with-name-collision')
    if official.read_text() != EXIT or len(list(styles.iterdir())) < 13:
        raise RuntimeError('Lost an author edit or missing reference styles')
    entry = draft / 'native.rs'
    entry.write_text(BANNER)
    capture('single-file', 'my-style')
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
    metrics = draft / 'visuals.rs'
    metrics.write_text(VISUALS)
    capture('visuals-only', 'my-style')
    if (output / 'visuals-only.png').read_bytes() == (output / 'official-with-name-collision.png').read_bytes():
        raise RuntimeError('Changing visual metrics did not affect the frame')
    # Invalid light mode must also prevent publishing a dark preview.
    metrics.write_text(VISUALS.replace('0.24', 'if dark { 0.24 } else { 2. }'))
    capture('invalid-visuals', 'my-style', failure='Invalid chat, sidebar or grid metrics')
    metrics.unlink()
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
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='puppyone developer test ') as tmp:
        check(args.binary.resolve(strict=True), args.output.resolve(), Path(tmp))
