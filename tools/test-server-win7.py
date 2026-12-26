"""Live, opt-in test on a dedicated Win7 VM. Captures the entire primary screen."""
import argparse
import base64
from pathlib import Path
import secrets
import subprocess
import uuid


def verify(reply, marker):
    output, separator, encoded = reply.partition(b"PNG=")
    if not separator or b"TEXT=" + marker.encode("ascii") not in output.splitlines():
        raise ValueError("The remote Notepad did not return the expected text and screenshot")
    image = base64.b64decode(b"".join(encoded.split()), validate=True)
    if not image.startswith(b"\x89PNG\r\n\x1a\n") or not image.endswith(b"IEND\xaeB\x60\x82"):
        raise ValueError("Incomplete screenshot")
    return image


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device", type=uuid.UUID, help="Exact personal Machine ID from computer ls")
    parser.add_argument("output", type=Path, help="New PNG path on the controlling computer")
    parser.add_argument("--computer", default="computer", help="PuppyOne Computer CLI executable")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("Choose a new output file")
    probe = Path(__file__).resolve().parents[1] / "tests/regression/server/live/win7/notepad.ps1"
    marker = "PuppyOne" + secrets.token_hex(6)
    script = probe.read_text(encoding="utf-8").replace("MARKER", marker)
    # Retain terminal stdin/stderr for the normal target and approval prompts.
    result = subprocess.run([args.computer, "execute", str(args.device), script],
                            check=True, stdout=subprocess.PIPE)
    image = verify(result.stdout, marker)
    with args.output.open("xb") as file:
        file.write(image)
    print(f"Verified {marker} and saved {len(image)} bytes to {args.output}")


if __name__ == "__main__":
    main()
