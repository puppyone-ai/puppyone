#!/usr/bin/env python3
"""Summarize opt-in Desktop and browser screen samples locally.

Use one file per capture, from a single Desktop run or browser page. The
output identifies files by position and streams by local ordinal only.
Quantiles are over measurement windows, not individual packets or frames.
video_payload_bytes is the last available track count. It can omit the tail
after the last sample and does not include input, feedback or TURN overhead.
"""
from __future__ import annotations

import argparse
import json
from collections import Counter, defaultdict
from math import ceil, isfinite
from pathlib import Path
from statistics import median

EVENT = "screen.webrtc.sample"

# Never copy an arbitrary path, input line, peer name, or extra field into
# the report. Browser sender measurements age out independently of getStats.
BROWSER = {
    "encoder_fps": "encoderFps", "fps_limit": "fpsLimit",
    "skipped": "skipped", "target_kbps": "targetKbps",
    "coalesced": "coalesced", "budget_kbps": "budgetKbps",
    "sender_loss_permille": "lossPermille", "capture_us": "captureUs",
    "encode_us": "encodeUs", "write_us": "writeUs",
}
VIEWER = {
    "decoded_fps": "decodedFps", "paint_fps": "fps",
    "received_kbps": "receivedKbps", "decode_us": "decodeUs",
    "ice_rtt_ms": "rttMs", "input_rtt_ms": "inputRttMs",
    "first_frame_ms": "firstFrameMs", "max_paint_gap_ms": "maxPaintGapMs",
}
# The WebRTC API returns cumulative counters. Preserve the last observation
# per connection rather than summing samples or treating totals as rates.
VIDEO_BYTES = "video_payload_bytes"
TOTALS = {"freeze_count": "freezeCount", "total_freezes_ms": "totalFreezesMs",
          VIDEO_BYTES: "videoPayloadBytes"}
# Native loss accounts for the higher of sender feedback and local gaps.
NATIVE = (set(BROWSER) | set(VIEWER)) - {
    "sender_loss_permille", "ice_rtt_ms", "first_frame_ms", "input_rtt_ms",
} | {"loss_permille", "first_decode_ms", "first_paint_ms", VIDEO_BYTES}


def sample(line):
    if EVENT not in line or len(line) > 16384:
        return None
    try:
        if line.lstrip().startswith("{"):
            record = json.loads(line)
            if record.get("event") != EVENT:
                return None
            item = record.get("fields")
            source = "desktop"
        else:
            _, marker, body = line.partition(EVENT + " ")
            if not marker:
                return None
            item = json.loads(body)
            source = "web"
    except (ValueError, RecursionError):
        return None
    if not isinstance(item, dict):
        return None
    stream = item.get("stream")
    if type(stream) is not int or not 1 <= stream <= 0xffffffff:
        return None
    if source == "desktop":
        sizes = [item.get(name + "_px") for name in ("encoded", "decoded", "paint")]
        metrics = {key: item.get(key) for key in NATIVE}
        if valid(item.get("input_rtt_us")):
            metrics["input_rtt_ms"] = item["input_rtt_us"] / 1000
    else:
        sender = item.get("sender")
        if not isinstance(sender, dict):
            sender = {}
        sizes = [[sender.get("width"), sender.get("height")],
                 [item.get("videoWidth"), item.get("videoHeight")],
                 [item.get("paintWidth"), item.get("paintHeight")]]
        metrics = {key: sender.get(field) for key, field in BROWSER.items()}
        metrics.update({key: item.get(field) for key, field in VIEWER.items()})
        metrics.update({key: item.get(field) for key, field in TOTALS.items()})
    if not pixels(sizes[1]):
        return None
    return (source, stream), sizes, metrics


def pixels(pair):
    return isinstance(pair, list) and len(pair) == 2 and all(
        type(value) is int and 1 <= value <= 65535 for value in pair
    )


def valid(value):
    return type(value) in (int, float) and 0 <= value <= 0xffffffff and isfinite(value)


def distribution(values):
    values.sort()
    return {"n": len(values), "median": round(median(values), 3),
            "p95": round(values[ceil(0.95 * len(values)) - 1], 3)}


def summarize(lines):
    counts = Counter()
    sizes = defaultdict(lambda: defaultdict(Counter))
    windows = defaultdict(lambda: defaultdict(list))
    totals = defaultdict(dict)
    for line in lines:
        parsed = sample(line)
        if parsed is None:
            continue
        stream, dimensions, metrics = parsed
        counts[stream] += 1
        for stage, pair in zip(("encoded", "decoded", "paint"), dimensions):
            if pixels(pair):
                sizes[stream][stage][f"{pair[0]}x{pair[1]}"] += 1
        for key, value in metrics.items():
            if key == VIDEO_BYTES:
                # Long sessions can exceed 4 GiB. Match safe browser integers
                # without relaxing the limits on timings and other metrics.
                if type(value) is int and 0 <= value <= (1 << 53) - 1:
                    totals[stream][key] = value
                continue
            if not valid(value) or (key.endswith("_us") and value == 0):
                continue
            if key in TOTALS:
                totals[stream][key] = value
                continue
            if key.startswith("first_") and windows[stream][key]:
                continue
            windows[stream][key].append(value)
    return [
        {"viewer": key[0], "stream": key[1], "samples": counts[key],
         "pixels": dict(sizes[key]),
         **({"totals": totals[key]} if totals[key] else {}),
         "measurements": {name: distribution(values)
                          for name, values in sorted(windows[key].items())}}
        for key in sorted(counts)
    ]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path, help="main.log or a saved Web console log")
    output = []
    for index, path in enumerate(parser.parse_args(argv).logs, 1):
        try:
            with path.open(encoding="utf-8", errors="replace") as lines:
                streams = summarize(lines)
        except OSError:
            parser.error(f"could not read capture {index}")
        if not streams:
            parser.error(f"no usable {EVENT} entries in capture {index}")
        output.append({"capture": index, "streams": streams})
    print(json.dumps(output, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
