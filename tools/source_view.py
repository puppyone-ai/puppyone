"""The Rust sources as the one `src/` tree the module paths name.

The crates live under client, shared, agent, desktop and server, but every crate re-exports
its modules under the names the sources use (`crate::platform`,
`crate::features::…`), so a module path still names exactly one file in a
single logical `src/` tree. The boundary checks reason in those module
paths; `view(root)` gives them that tree:

    view/src/…              → every crate's src/ (crate roots excluded)
    view/crates/<po-x>/     → each crate's lib.rs and Cargo.toml
    view/Cargo.toml         → the app's manifest (po-app)

Files are symlinks to the real ones, so the checks read live sources;
the view is a temporary folder under target/ that lives for one run.
`physical(text)` turns the view's paths in a message back into real ones.
With the old one-tree layout (and the checks' self-tests) `view(root)` is
`root` itself.
"""
from pathlib import Path
import atexit
import os
import re
import shutil
import subprocess
import tempfile

LAYERS = ('shared/rust', 'agent', 'desktop', 'server', 'server/modules')
_REAL = {}
_JUNCTIONS = []


def crate_dirs(root):
    dirs = [p for layer in LAYERS if (root / layer).is_dir()
            for p in (root / layer).iterdir() if (p / 'Cargo.toml').is_file()]
    for name in ('client', 'server/runtime/ports'):
        if (root / name / 'Cargo.toml').is_file():
            dirs.append(root / name)
    return sorted(dirs)


def crate_name(crate):
    m = re.search(r'^name\s*=\s*"([^"]+)"', (crate / 'Cargo.toml').read_text(encoding='utf-8'), re.M)
    return m.group(1)


def _cleanup(out, junctions):
    # Remove NTFS junctions explicitly before rmtree so targets are never traversed.
    for junction in junctions:
        try:
            if junction.exists() or junction.is_symlink():
                os.rmdir(junction)
        except OSError:
            pass
    shutil.rmtree(out, ignore_errors=True)


def _link(view, logical, real):
    dst = view / logical
    # copy2 follows an existing link. Never let a second crate overwrite
    # the first crate's real source through the temporary view.
    if os.path.lexists(dst):
        raise ValueError(f"duplicate logical source {logical}: {_REAL.get(logical.as_posix())} and {real}")
    dst.parent.mkdir(parents=True, exist_ok=True)
    try:
        dst.symlink_to(real)
    except OSError:
        try:
            os.link(real, dst)
        except OSError:
            shutil.copy2(real, dst)
    _REAL[logical.as_posix()] = real


def _link_dir(view, name, real, junctions):
    dst = view / name
    try:
        dst.symlink_to(real, target_is_directory=True)
    except OSError:
        if os.name == 'nt':
            proc = subprocess.run(
                ['cmd', '/c', 'mklink', '/J', str(dst), str(real)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            if proc.returncode == 0 and dst.exists():
                junctions.append(dst)
                return
        shutil.copytree(real, dst)


def view(root):
    root = Path(root)
    if (root / 'src').is_dir() or not crate_dirs(root):
        return root
    # One view per run (checks run side by side), removed when the run ends.
    (root / 'target').mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix='source-view-', dir=root / 'target'))
    junctions = []
    atexit.register(_cleanup, out, junctions)
    _REAL.clear()
    for crate in crate_dirs(root):
        src = crate / 'src'
        for path in sorted(src.rglob('*')):
            if path.is_file() and path != src / 'lib.rs':
                logical = path.relative_to(src)
                # A module owns its service.rs and platform/ adapter names.
                # Preserve the existing Agent logical paths for policy checks.
                if crate == root / 'server/runtime/ports':
                    logical = Path('server/runtime/ports') / logical
                elif crate.parent == root / 'server':
                    logical = Path('server') / crate.name / logical
                elif crate.parent == root / 'server/modules' and crate.name != 'agent-runtime':
                    logical = Path('server_modules') / crate.name / logical
                _link(out, Path('src') / logical, path)
        name = crate_name(crate)
        if name == 'po-app':
            _link(out, Path('Cargo.toml'), crate / 'Cargo.toml')
        else:
            _link(out, Path('crates') / name / 'lib.rs', src / 'lib.rs')
            _link(out, Path('crates') / name / 'Cargo.toml', crate / 'Cargo.toml')
    for name in ('assets', 'fixtures', 'tools', 'contracts'):
        if (root / name).is_dir():
            _link_dir(out, name, root / name, junctions)
    return out


def physical(text, root=None):
    """`src/a/b.rs` (and `crates/po-x/…`) in `text` → the real path, relative to `root`."""
    def real(m):
        key = m.group(0).replace('\\', '/')
        target = _REAL.get(key)
        if target is None:
            return m.group(0)
        return target.relative_to(root).as_posix() if root else target.as_posix()
    # Only a path that starts here: `desktop/app/src/…` is already real.
    return re.sub(r'(?<![\w./-])(?:(?:src|crates/po-[a-z-]+)/[\w./-]+\.(?:rs|toml)|Cargo\.toml)', real, text)
