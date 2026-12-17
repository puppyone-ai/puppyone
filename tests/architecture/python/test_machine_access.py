import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import uuid

spec = importlib.util.spec_from_file_location("pairs", Path(__file__).resolve().parents[3] / "tools" / "verify-machine-access.py")
pairs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pairs)


class MachineAccessTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        output = contextlib.redirect_stdout(io.StringIO())
        output.__enter__()
        self.addCleanup(output.__exit__, None, None, None)

    def test_marker_is_fresh_and_identifies_the_host_with_exact_line_endings(self):
        one = pairs.prepare(self.root)
        two = pairs.prepare(self.root)
        self.assertNotEqual(one, two)
        code = str(uuid.UUID(one.name.removeprefix("PuppyOne-check-")))
        self.assertEqual((one / "分享方.txt").read_bytes(), f"{sys.platform}\r\n{code}\r\n".encode())

    def test_both_roles_and_both_permissions_are_required_for_every_pair(self):
        def record(client, host, mode):
            code = str(uuid.uuid4())
            row = dict(client=client, host=host, mode=mode, code=code, suite=1)
            (self.root / f"{code}.json").write_text(json.dumps(row), encoding="utf-8")

        self.assertFalse(pairs.matrix(self.root))
        for client in pairs.SYSTEMS:
            for host in pairs.SYSTEMS:
                record(client, host, "files")
                if (client, host) != ("win32", "linux"):
                    record(client, host, "agent")
        record("linux", "win32", "agent")
        self.assertFalse(pairs.matrix(self.root))
        record("win32", "linux", "agent")
        self.assertTrue(pairs.matrix(self.root))

    def test_incomplete_result_cannot_qualify(self):
        (self.root / "bad.json").write_text('{"suite": 1}', encoding="utf-8")
        with self.assertRaises(ValueError):
            pairs.matrix(self.root)

    def test_no_fallback_to_personal_account(self):
        with patch.dict(pairs.os.environ, {}, clear=True), self.assertRaises(ValueError):
            pairs.check(None)
