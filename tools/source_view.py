"""The Rust sources as the one `src/` tree the module paths name.

The crates live in `core/*/`, `desktop/*/` and `host/*/`, but every crate re-exports
its modules under the names the sources use (`crate::platform`,
`crate::features::…`), so a module path still names exactly one file in a
single logical `src/` tree. The boundary checks reason in those module
paths; `view(root)` gives them that tree:

    view/src/…              → every crate's src/ (crate roots excluded)
    view/crates/<po-x>/     → each crate's lib.rs and Cargo.toml
    view/Cargo.toml         → the app's manifest (po-app)
    view/native-editor-probe → tools/native-editor-probe

Files are symlinks to the real ones, so the checks read live sources;
the view is a temporary folder under target/ that lives for one run.
`physical(text)` turns the view's paths in a message back into real ones.
With the old one-tree layout (and the checks' self-tests) `view(root)` is
`root` itself.
"""
from pathlib import Path
import atexit
import re
import shutil
import tempfile

LAYERS = ('core', 'desktop', 'host')
_REAL = {}


def crate_dirs(root):
    return sorted(p for layer in LAYERS if (root / layer).is_dir()
                  for p in (root / layer).iterdir() if (p / 'Cargo.toml').is_file())


def crate_name(crate):
    m = re.search(r'^name\s*=\s*"([^"]+)"', (crate / 'Cargo.toml').read_text(encoding='utf-8'), re.M)
    return m.group(1)


def _link(view, logical, real):
    dst = view / logical
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.symlink_to(real)
    _REAL[str(logical)] = real


def view(root):
    root = Path(root)
    if (root / 'src').is_dir() or not crate_dirs(root):
        return root
    # One view per run (checks run side by side), removed when the run ends.
    (root / 'target').mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix='source-view-', dir=root / 'target'))
    atexit.register(shutil.rmtree, out, True)
    _REAL.clear()
    for crate in crate_dirs(root):
        src = crate / 'src'
        for path in sorted(src.rglob('*')):
            if path.is_file() and path != src / 'lib.rs':
                _link(out, Path('src') / path.relative_to(src), path)
        name = crate_name(crate)
        if name == 'po-app':
            _link(out, Path('Cargo.toml'), crate / 'Cargo.toml')
        else:
            _link(out, Path('crates') / name / 'lib.rs', src / 'lib.rs')
            _link(out, Path('crates') / name / 'Cargo.toml', crate / 'Cargo.toml')
    probe = root / 'tools' / 'native-editor-probe'
    if probe.is_dir():
        (out / 'native-editor-probe').symlink_to(probe)
    for name in ('assets', 'fixtures', 'tools', 'contracts'):
        if (root / name).is_dir():
            (out / name).symlink_to(root / name)
    return out


def physical(text, root=None):
    """`src/a/b.rs` (and `crates/po-x/…`) in `text` → the real path, relative to `root`."""
    def real(m):
        target = _REAL.get(m.group(0))
        if target is None:
            return m.group(0)
        return str(target.relative_to(root)) if root else str(target)
    # Only a path that starts here: `desktop/app/src/…` is already real.
    return re.sub(r'(?<![\w./-])(?:(?:src|crates/po-[a-z-]+)/[\w./-]+\.(?:rs|toml)|Cargo\.toml)', real, text)
