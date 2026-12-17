"""Pin the cloud streamer sources so a desktop checkout builds without a sibling repo."""

import argparse
from pathlib import Path
import shutil


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cloud", type=Path, help="puppyone-cloud checkout")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    src = args.cloud / "backend/agent-worker/screen/stream"
    dst = Path(__file__).resolve().parents[1] / "vendor/puppyone-stream"
    files = [Path("Cargo.toml"), Path("build.rs")] + [
        p.relative_to(src) for p in (src / "src").rglob("*") if p.is_file()
    ]
    if not files or not (src / "src/lib.rs").is_file():
        raise SystemExit("missing streamer library")
    for rel in files:
        if args.check:
            if (src / rel).read_bytes() != (dst / rel).read_bytes():
                raise SystemExit(f"stream mismatch: {rel}")
        else:
            (dst / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src / rel, dst / rel)
    stale = [
        p
        for p in (dst / "src").rglob("*")
        if p.is_file() and p.relative_to(dst) not in files
    ]
    if stale:
        raise SystemExit(f"stale streamer files: {stale}")


if __name__ == "__main__":
    main()
