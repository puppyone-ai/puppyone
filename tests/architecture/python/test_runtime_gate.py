import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('runtime_gate', (Path(__file__).resolve().parents[3] / "tools" / 'verify-agent-runtimes.py'))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class RuntimeScope(unittest.TestCase):
    def test_staging_checks_all_installed_clis_without_model_keys(self):
        names = ['claude-init', 'codex-discovery', 'codex-inspect', 'handshake-claude', 'handshake-codex']
        self.assertEqual(gate.select_checks(names), names)
        self.assertTrue(set(names).isdisjoint(gate.INFERENCE))

    def test_default_runs_each_handshake_without_inference(self):
        selected = gate.select_checks()
        self.assertEqual(set(selected), {'puppyone-native', 'pty', *gate.HANDSHAKES})
        self.assertEqual(len(selected), 6)

    def test_live_scope_has_all_four_independent_roundtrips(self):
        self.assertEqual(set(gate.select_checks(live=True)), set(gate.CHECKS))

    def test_compatibility_alias_expands_without_duplicates(self):
        self.assertEqual(gate.select_checks(['handshakes', 'handshake-codex']), gate.HANDSHAKES)

    def test_explicit_inference_cannot_bypass_opt_in(self):
        for runtime in gate.INFERENCE:
            with self.subTest(runtime=runtime):
                with self.assertRaises(ValueError):
                    gate.select_checks([runtime])
                self.assertEqual(gate.select_checks([runtime], live=True), [runtime])
        with self.assertRaises(ValueError):
            gate.select_checks(['absent'], live=True)

    def test_runtime_checks_target_po_providers_crate(self):
        for name, (package, test_path, _) in gate.CHECKS.items():
            if name == 'pty':
                self.assertEqual(package, 'po-platform')
            else:
                self.assertEqual(package, 'po-providers', f'{name} ({test_path}) lives in po-providers')
