"""The two opt-in viewer log formats share units, privacy and stream boundaries."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
import tempfile
import unittest

import screen_metrics as metrics


def desktop(**fields):
    return json.dumps({"event": metrics.EVENT, "fields": {
        "stream": 1, "decoded_px": [1920, 1246], "first_paint_ms": 390,
        "user": "not-in-report", **fields
    }})


def browser(**fields):
    return "bundle.js:42 screen.webrtc.sample " + json.dumps({
        "stream": 1, "videoWidth": 1024, "videoHeight": 768, "fps": 24, **fields
    })


class ScreenMetrics(unittest.TestCase):
    def test_does_not_mix_previews_or_reconnects_with_the_primary(self):
        a, b, c = metrics.summarize([
            desktop(input_rtt_us=1234, loss_permille=0, encode_us=0, paint_fps=None),
            desktop(stream=2, decoded_px=[512, 384], input_rtt_us=12000),
            desktop(input_rtt_us=2500, encode_us=1700, paint_fps=25),
            desktop(stream=3, input_rtt_us=100),
        ])
        self.assertEqual(a["samples"], 2)
        self.assertEqual(b["pixels"]["decoded"], {"512x384": 1})
        self.assertEqual(c["stream"], 3)
        m = a["measurements"]
        self.assertEqual(m["input_rtt_ms"], {"n": 2, "median": 1.867, "p95": 2.5})
        self.assertEqual(m["first_paint_ms"]["n"], 1)
        self.assertEqual(m["encode_us"]["n"], 1)
        self.assertEqual(m["loss_permille"]["median"], 0)
        self.assertEqual(m["paint_fps"]["n"], 1)

    def test_browser_reports_separate_clocks_and_ages_out_missing_counters(self):
        (summary,) = metrics.summarize([
            browser(sender={"width": 1024, "height": 768, "lossPermille": 5, "encodeUs": 250},
                    inputRttMs=12.5, rttMs=10, paintWidth=1536, paintHeight=1152),
            browser(fps=0),
        ])
        self.assertEqual(summary["pixels"]["paint"], {"1536x1152": 1})
        self.assertEqual(summary["pixels"]["encoded"], {"1024x768": 1})
        m = summary["measurements"]
        self.assertEqual(m["paint_fps"]["median"], 12)
        self.assertEqual(m["ice_rtt_ms"]["median"], 10)
        self.assertEqual(m["input_rtt_ms"]["median"], 12.5)
        self.assertEqual(m["sender_loss_permille"]["n"], 1)
        self.assertEqual(m["encode_us"]["n"], 1)
        self.assertNotIn("received_kbps", m)

    def test_unrelated_or_malformed_fields_cannot_escape_the_report(self):
        lines = ["junk", "screen.webrtc.sample null", "screen.webrtc.sample {",
                 desktop(stream=True), desktop(stream="machine"), desktop(decoded_px=[1]),
                 desktop().replace(metrics.EVENT, "irrelevant"),
                 browser(videoWidth=0), browser(stream=-1),
                 browser(sender="secret", receivedKbps=float("inf"), decodeUs=-100,
                         firstFrameMs=True, paintHeight="secret", paintWidth=100)]
        (report,) = metrics.summarize(lines)
        self.assertEqual(report["measurements"], {"paint_fps": {"n": 1, "median": 24, "p95": 24}})
        self.assertNotIn("secret", json.dumps(report))

    def test_only_ordinals_are_reported_and_empty_files_are_not_successes(self):
        with tempfile.TemporaryDirectory() as temp:
            a, b = Path(temp)/"private-A", Path(temp)/"private-B"
            a.write_text(desktop(), encoding="utf-8")
            b.write_text(browser(), encoding="utf-8")
            with redirect_stdout(io.StringIO()) as output:
                metrics.main([str(a), str(b)])
            captures = json.loads(output.getvalue())
            self.assertEqual([item["capture"] for item in captures], [1, 2])
            self.assertNotIn("private", output.getvalue())
            self.assertNotIn("not-in-report", output.getvalue())
            b.write_text("unrelated", encoding="utf-8")
            with redirect_stderr(io.StringIO()) as errors, self.assertRaises(SystemExit):
                metrics.main([str(a), str(b)])
            self.assertNotIn("private", errors.getvalue())
