#!/usr/bin/env python3
"""Render bundled Agent View presets in isolated dev-capture profiles.

Build with cargo build --locked -p po-app --bin puppy-one-rust --features dev-capture.
The .json next to each PNG records the native geometry, including display scale.
"""
import argparse
import csv
from concurrent.futures import ThreadPoolExecutor
import json
import os
import shutil
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
STYLES = ROOT / "styles"


def capture(options, task, *, appearance=None, developer=False):
    name, mode = task
    source = "creative-copy" if developer and options.verify_inheritance else name
    drawer = options.drawer
    name_prefix = f"{name}-location" if options.location else name
    base = f"{name_prefix}{'-drawer' if drawer else ''}-{mode}"
    if developer:
        base += "-developer"
    output = options.output / f"{base}.png"
    preferences = {"workbench_template": name}
    steps = ["view:agent", f"workbench-template:{name}"]
    # Soda includes its own sidebar layout as well as the shared workbench.
    if name == "soda":
        preferences["left_sidebar_template"] = [name, name]
        steps.append(f"sidebar-template:{name}/{name}")
    if developer:
        # The child must activate its own style, independently of the
        # official window’s persisted style and sidebar choices.
        preferences = {}
        steps = ["view:agent"]
    if options.overview:
        steps.append("style-grid")
    elif options.verify_inheritance:
        steps.append("style-combined")
    steps.extend(["preset-fixture", "chat-fixture"])
    if options.overview:
        steps.append("overview-fixture")
    if options.location:
        steps.append("location-fixture")
    if drawer:
        steps.append("show-context-drawer")
    # An offscreen window can inherit the real pointer position on macOS.
    # Clear hover in this GPUI window only, including after drawer animation.
    steps.extend(["move:-1,-1", "wait:1150"])
    if drawer:
        # The spring advances in bounded frame steps. A busy worker can reach
        # the wall clock deadline before it has painted the open drawer.
        steps.extend(["wait:0"] * 12)
    steps.extend(["move:-1,-1", "wait:0"])
    with tempfile.TemporaryDirectory(prefix="puppyone-preset-") as tmp:
        profile = Path(tmp)
        screenshot = profile / f"{base}.png"
        (profile / "preferences.json").write_text(json.dumps({
            "version": 3, "theme_mode": mode, "dark": mode == "dark",
            "workspace_view": "agent", "experimental": preferences,
            # An outbound computer picker must work with inbound access off.
            "automatic_computer_access": False,
        }))
        # Never inherit an author's live appearance directory or active profile.
        env = dict({k: v for k, v in os.environ.items() if not k.startswith("PUPPYONE_")},
                   PUPPYONE_RUST_DATA_DIR=str(profile),
                   PUPPYONE_APPEARANCE_DIR=str(appearance or profile / "appearance"),
                   PUPPYONE_SCREENSHOT=str(screenshot), PUPPYONE_SCREENSHOT_OFFSCREEN="1",
                   PUPPYONE_THEME=mode, PUPPYONE_TEXT_SCALE=options.scale,
                   PUPPYONE_WIDTH=str(options.width),
                   PUPPYONE_HEIGHT=str(options.height), PUPPYONE_CAPTURE_SCENARIO=";".join(steps))
        if options.compare_native or options.verify_inheritance:
            env["PUPPYONE_CAPTURE_CARD_IDS"] = "1"
        if options.location:
            home = (profile / "home").resolve()
            (home / "code" / "puppyone").mkdir(parents=True)
            env.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
            env.setdefault("CARGO_HOME", str(Path.home() / ".cargo"))
            env.update(HOME=str(home), USERPROFILE=str(home))
        command = [options.binary]
        if developer:
            command.extend(["--capture-trusted-ui", source])
        if developer:
            cache = appearance.parent / "cache"
            if cache.exists():
                cache.rename(profile / "cache")
        run = subprocess.run(command, cwd=profile, env=env, capture_output=True, timeout=240)
        if developer and (profile / "cache").is_dir():
            (profile / "cache").rename(cache)
        metadata = screenshot.with_suffix(".json")
        if run.returncode or not screenshot.is_file() or not metadata.is_file():
            raise RuntimeError(f"Capture failed for {base}. Check the dev-capture build. "
                               + run.stderr.decode(errors="replace")[-1500:])
        geometry = json.loads(metadata.read_bytes())
        if geometry["framework"] != "GPUI" or (geometry["auxiliary"][2] > 0) != drawer:
            raise RuntimeError(f"Unexpected layout for {base}: {geometry}")
        if options.verify_inheritance and geometry.get("overview") != options.overview:
            raise RuntimeError(f"Unexpected Home state for {base}: {geometry}")
        if geometry["dark"] != (mode == "dark"):
            raise RuntimeError(f"Wrong appearance for {base}: {geometry}")
        # A layout-only style inherits Default's colours even with a native root.
        own_palette = name != "default" and (STYLES / name / "theme.rs").is_file()
        expected = f"style:{name}" if own_palette else "default.neutral"
        if geometry["palette"] != expected:
            raise RuntimeError(f"Expected {expected}, got {geometry['palette']} for {base}")
        # Native roots carry their source id, with no guest module digest.
        root = source if (ROOT / "styles" / name / "main.rs").is_file() else None
        if geometry["displayedModule"] != root:
            raise RuntimeError(f"Expected native root {root} for {base}: {geometry}")
        if geometry["editor"][2] <= 0 or geometry["editor"][3] <= 0:
            raise RuntimeError(f"Clipped editor for {base}: {geometry}")
        if drawer and geometry["header"][2] >= 1400:
            left, _, width, _ = geometry["editor"]
            if abs(left + width - geometry["auxiliary"][0]) > 1:
                raise RuntimeError(f"Drawer still moving for {base}: {geometry}")
        output.write_bytes(screenshot.read_bytes())
        output.with_suffix(".json").write_bytes(metadata.read_bytes())
        print(output, flush=True)
        return output, geometry


def compare(options, tasks, appearance):
    from PIL import Image, ImageChops

    failures = []
    readings = {}
    with (options.output / "pairs.csv").open("w", newline="") as csvfile:
        writer = csv.writer(csvfile)
        writer.writerow(["style", "mode", "bundled", "developer", "geometry", "pixels_over_8", "pixels"])
        # Only execute copies shipped by this binary. Reuse their isolated
        # compiler cache, never the author's live appearance directory.
        for name, mode in tasks:
            args = options, (name, mode)
            left, a = capture(*args, appearance=appearance)
            if options.verify_inheritance:
                # Copy only installed reference sources seeded in a fresh profile.
                # A different ID makes any special-case treatment observable.
                original = appearance / "styles" / name
                copy = appearance / "styles" / "creative-copy"
                if not copy.exists():
                    shutil.copytree(original, copy)
            right, b = capture(*args, appearance=appearance, developer=True)
            keys = ("header", "explorer", "editor", "auxiliary", "footer",
                    "pixelsPerPoint", "palette", "displayedModule", "dark")
            if options.verify_inheritance:
                # capture() checked the source IDs separately. Neither can
                # silently pass by falling back to the other one's root view.
                keys = tuple(k for k in keys if k != "displayedModule") + ("reading", "overview")
                readings[mode] = a["reading"][0]
                if a["displayedModule"] == b["displayedModule"]:
                    raise RuntimeError(f"No independent developer render: {a}, {b}")
            same = all(a[key] == b[key] for key in keys)
            with Image.open(left) as x, Image.open(right) as y:
                if x.size != y.size:
                    raise RuntimeError(f"Frame size mismatch: {x.size} vs {y.size}")
                r, g, blue = ImageChops.difference(x.convert("RGB"), y.convert("RGB")).split()
                peak = ImageChops.lighter(ImageChops.lighter(r, g), blue)
                changed = sum(peak.histogram()[9:])
                pixels = x.width * x.height
            writer.writerow([name, mode, left.name, right.name, same, changed, pixels])
            csvfile.flush()
            print(f"{name} {mode}: geometry={same}, changed={changed}/{pixels}", flush=True)
            # Tolerate a blinking caret or anti-aliasing of a few live glyphs.
            if not same or changed > pixels * 0.002:
                failures.append((name, mode))
    if failures:
        raise SystemExit(f"Native UI differences in {failures}")
    return readings


def verify_inheritance(options, appearance):
    # Three scales in a real chat, plus each alternate window layout. Use the
    # same preset session and compare actual rendered pixels in both modes.
    cases = [("chat-" + scale, dict(scale=scale)) for scale in ("small", "medium", "large")]
    cases += [("narrow", dict(width=900)), ("drawer", dict(drawer=True, width=1440)),
              ("home", dict(overview=True))]
    previous = {}
    for case, overrides in cases:
        settings = vars(options) | dict(output=options.output / case) | overrides
        current = argparse.Namespace(**settings)
        current.output.mkdir(parents=True, exist_ok=True)
        readings = compare(current, [("default", mode) for mode in options.modes], appearance)
        if case.startswith("chat-"):
            # Equally wrong output from both renderers must not pass by
            # ignoring all three text preferences.
            for mode, size in readings.items():
                if size <= previous.get(mode, 0):
                    raise RuntimeError(f"Text size did not increase at {case} in {mode}: {size}")
            previous = readings


def main():
    presets = sorted(path.name for path in STYLES.iterdir() if path.is_dir())
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/puppy-one-rust")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--styles", nargs="+", choices=presets, default=presets)
    parser.add_argument("--modes", nargs="+", choices=("light", "dark"), default=["dark", "light"])
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument("--drawer", action="store_true")
    parser.add_argument("--scale", choices=("small", "medium", "large"), default="medium")
    parser.add_argument("--overview", action="store_true", help="Show All Computers")
    parser.add_argument("--verify-inheritance", action="store_true",
                        help="Compare Default with its renamed Rust copy at three scales, narrow, drawer and Home")
    parser.add_argument("--location", action="store_true",
                        help="Show a nested conversation path and a simulated second computer")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--compare-native", action="store_true",
                        help="Compare bundled and editable copies using a packaged capture SDK and Pillow")
    options = parser.parse_args()
    options.binary = options.binary.resolve(strict=True)
    options.output.mkdir(parents=True, exist_ok=True)
    tasks = [(name, mode) for name in options.styles for mode in options.modes]
    if options.compare_native or options.verify_inheritance:
        with tempfile.TemporaryDirectory(prefix="puppyone-appearance-") as tmp:
            appearance = Path(tmp) / "appearance"
            if options.verify_inheritance:
                if options.location or options.overview or options.drawer or options.compare_native:
                    parser.error("--verify-inheritance selects its own scenes")
                return verify_inheritance(options, appearance)
            return compare(options, tasks, appearance)
    with ThreadPoolExecutor(options.jobs) as pool:
        list(pool.map(lambda task: capture(options, task), tasks))


if __name__ == "__main__":
    main()
