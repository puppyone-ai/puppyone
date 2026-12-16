#!/usr/bin/env python3
"""Verify the native registry. Historical exporter fixtures are opt-in."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
STYLES = ROOT / "styles"
EXAMPLES = ROOT / "desktop/ui-templates/examples"
BUILTINS = ROOT / "assets/ui-templates"


def export(source, output, adaptive=True):
    command = ["cargo", "run", "--locked", "-q", "-p", "po-ui-templates",
               "--bin", "puppyone-template", "--", str(output)]
    if adaptive:
        command.append("--adaptive")
    subprocess.run(command, cwd=ROOT, check=True,
                   env=dict(os.environ, PUPPYONE_TEMPLATE_SOURCE=str(source)))


def files(root):
    return {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="refresh generated manifests and images")
    parser.add_argument("--legacy", action="store_true", help="check the historical package fixtures")
    args = parser.parse_args()
    if not args.legacy and not args.write:
        subprocess.run(["cargo", "test", "--locked", "-p", "po-app", "--bin", "puppy-one-rust",
                        "--features", "dev-capture", "ui_templates::native::"], cwd=ROOT, check=True)
        return
    with tempfile.TemporaryDirectory() as temp:
        out = Path(temp)
        export(STYLES / "default", out / "official", False)
        official = (out / "official/manifest.json").read_bytes()
        checked = BUILTINS / "official/workbench.json"
        if args.write:
            checked.write_bytes(official)
        if checked.read_bytes() != official:
            raise SystemExit("Official's exported workbench is stale")
        # Retain the historical sidecar fixtures for migration tests.
        for name, view in json.loads(official)["sidebar"].items():
            path = BUILTINS / "official/agent_sidebar" / f"{name}.json"
            if not path.exists() or json.loads(path.read_bytes()) != view:
                if not args.write:
                    raise SystemExit(f"Official's exported sidebar is stale: {name}")
                path.write_text(json.dumps(view, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        presets = BUILTINS / "presets"
        for source in sorted(STYLES.iterdir()):
            if source.is_dir() and not (source / "main.rs").exists():
                export(source, out / "presets" / source.name)
        # Wasm compositions are built and verified by pack_compositions.
        compositions = {d.name for d in STYLES.iterdir()
                        if d.name != "default" and (d / "main.rs").is_file()}

        for name in compositions:
            package = presets / name
            manifest = json.loads((package / "manifest.json").read_bytes())
            module = f"{manifest['digest']}.wasm"
            if not (package / module).is_file() or not (package / "manifest.json").is_file():
                raise SystemExit(f"Check module for {name} with pack_compositions")

        def native_packages():
            return {path: data for path, data in files(presets).items()
                    if path.parts[0] not in compositions and path.name not in {"preview-light.jpg", "preview-dark.jpg"}}

        expected, actual = files(out / "presets"), native_packages()
        if args.write:
            for path, data in expected.items():
                (presets / path).parent.mkdir(parents=True, exist_ok=True)
                (presets / path).write_bytes(data)
            for path in actual.keys() - expected.keys():
                if path.suffix == ".jpg" and len(path.stem) == 64:
                    (presets / path).unlink()
            actual = native_packages()
        stale = [str(p) for p in expected.keys() | actual.keys() if expected.get(p) != actual.get(p)]
        if stale:
            raise SystemExit(f"Run tools/check-rust-styles.py --write. Stale files {sorted(stale)}")
        for name in ["afterglow", "ink", "midnight", "roomy", "studio", "website"]:
            export(EXAMPLES / name, out / name)
    print("Checked Official, preset packages and previous author examples.")


if __name__ == "__main__":
    main()
