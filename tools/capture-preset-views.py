#!/usr/bin/env python3
"""Render bundled Agent View presets in isolated dev-capture profiles.

Build with cargo build --locked -p po-app --bin puppy-one-rust --features dev-capture.
The .json next to each PNG records the native geometry, including display scale.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PRESETS = ROOT / "assets/ui-templates/presets"


def capture(options, task):
    name, mode = task
    drawer = options.drawer
    name_prefix = f"{name}-location" if options.location else name
    base = f"{name_prefix}{'-drawer' if drawer else ''}-{mode}"
    output = options.output / f"{base}.png"
    preferences = {"workbench_template": name}
    steps = ["view:agent", f"workbench-template:{name}"]
    # Soda includes its own sidebar layout as well as the shared workbench.
    if name == "soda":
        preferences["left_sidebar_template"] = [name, name]
        steps.append(f"sidebar-template:{name}/{name}")
    steps.extend(["preset-fixture", "chat-fixture"])
    if options.location:
        preferences["host_devices"] = True
        steps.append("location-fixture")
    if drawer:
        steps.append("show-context-drawer")
    steps.append("wait:1150")
    if drawer:
        # The spring advances in bounded frame steps. A busy worker can reach
        # the wall clock deadline before it has painted the open drawer.
        steps.extend(["wait:0"] * 12)
    with tempfile.TemporaryDirectory(prefix="puppyone-preset-") as tmp:
        profile = Path(tmp)
        screenshot = profile / f"{base}.png"
        (profile / "preferences.json").write_text(json.dumps({
            "version": 2, "theme_mode": mode, "dark": mode == "dark",
            "workspace_view": "agent", "experimental": preferences,
        }))
        # Never inherit an author's live appearance directory or active profile.
        env = dict({k: v for k, v in os.environ.items() if not k.startswith("PUPPYONE_")},
                   PUPPYONE_RUST_DATA_DIR=str(profile),
                   PUPPYONE_APPEARANCE_DIR=str(profile / "appearance"),
                   PUPPYONE_SCREENSHOT=str(screenshot), PUPPYONE_SCREENSHOT_OFFSCREEN="1",
                   PUPPYONE_THEME=mode, PUPPYONE_WIDTH=str(options.width),
                   PUPPYONE_HEIGHT=str(options.height), PUPPYONE_CAPTURE_SCENARIO=";".join(steps))
        if options.location:
            home = (profile / "home").resolve()
            (home / "code" / "puppyone").mkdir(parents=True)
            env.update(HOME=str(home), USERPROFILE=str(home))
        run = subprocess.run([options.binary], cwd=ROOT, env=env, capture_output=True, timeout=120)
        metadata = screenshot.with_suffix(".json")
        if run.returncode or not screenshot.is_file() or not metadata.is_file():
            raise RuntimeError(f"Capture failed for {base}. Check the dev-capture build. "
                               + run.stderr.decode(errors="replace")[-1500:])
        geometry = json.loads(metadata.read_bytes())
        if geometry["framework"] != "GPUI" or (geometry["auxiliary"][2] > 0) != drawer:
            raise RuntimeError(f"Unexpected layout for {base}: {geometry}")
        if geometry["dark"] != (mode == "dark"):
            raise RuntimeError(f"Wrong appearance for {base}: {geometry}")
        expected = "default.neutral" if name == "default" else f"style:{name}"
        if geometry["palette"] != expected:
            raise RuntimeError(f"Expected {expected}, got {geometry['palette']} for {base}")
        # A palette can already be active while the first view is still
        # being evaluated, or if the worker fell back after a bad module.
        manifest = PRESETS / name / "manifest.json"
        digest = None if name == "default" else json.loads(manifest.read_bytes()).get("digest")
        if geometry["displayedModule"] != digest:
            raise RuntimeError(f"Expected active module {digest} for {base}: {geometry}")
        if geometry["editor"][2] <= 0 or geometry["editor"][3] <= 0:
            raise RuntimeError(f"Clipped editor for {base}: {geometry}")
        if drawer and geometry["header"][2] >= 1400:
            left, _, width, _ = geometry["editor"]
            if abs(left + width - geometry["auxiliary"][0]) > 1:
                raise RuntimeError(f"Drawer still moving for {base}: {geometry}")
        output.write_bytes(screenshot.read_bytes())
        output.with_suffix(".json").write_bytes(metadata.read_bytes())
        print(output, flush=True)


def main():
    presets = ["default"] + sorted(path.parent.name for path in PRESETS.glob("*/manifest.json"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/puppy-one-rust")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--styles", nargs="+", choices=presets, default=presets)
    parser.add_argument("--modes", nargs="+", choices=("light", "dark"), default=["dark", "light"])
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument("--drawer", action="store_true")
    parser.add_argument("--location", action="store_true",
                        help="Show a nested conversation path and a simulated second computer")
    parser.add_argument("--jobs", type=int, default=2)
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    options.output.mkdir(parents=True, exist_ok=True)
    tasks = [(name, mode) for name in options.styles for mode in options.modes]
    with ThreadPoolExecutor(options.jobs) as pool:
        list(pool.map(lambda task: capture(options, task), tasks))


if __name__ == "__main__":
    main()
