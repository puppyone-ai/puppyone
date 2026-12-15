import tempfile
import unittest
from pathlib import Path
from source_identity import ROOT_FILES, source_hashes, verify_source_receipt


class SourceIdentity(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        for name in ROOT_FILES:
            (self.root / name).write_text(name)
        (self.root / 'core/kit/src').mkdir(parents=True)
        (self.root / 'core/kit/src/lib.rs').write_text('pub fn shipped() {}')
        self.receipt = dict(passed=True, sourceUnchangedDuringVerification=True,
                            sourceHashes=source_hashes(self.root))

    def test_routes_shared_bridge_and_workflows_invalidate_evidence(self):
        for path in ['contracts/host-agent-session-v2.json', 'tests/config/ci-routes.toml', 'tests/regression/foo.rs',
                     '.github/workflows/rust-tests.yml', 'mobile/bridge/src/lib.rs']:
            file = self.root / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text('changed')
            with self.assertRaisesRegex(ValueError, 'Source changed'):
                verify_source_receipt(self.receipt, self.root)
            file.unlink()

    def test_added_removed_and_modified_source_invalidates_the_receipt(self):
        verify_source_receipt(self.receipt, self.root)
        extra = self.root / 'core/kit/src/added.rs'
        extra.write_text('new implementation')
        with self.assertRaisesRegex(ValueError, 'added.rs'):
            verify_source_receipt(self.receipt, self.root)
        extra.unlink()
        source = self.root / 'core/kit/src/lib.rs'
        source.write_text('changed implementation')
        with self.assertRaisesRegex(ValueError, 'lib.rs'):
            verify_source_receipt(self.receipt, self.root)
        source.unlink()
        with self.assertRaisesRegex(ValueError, 'lib.rs'):
            verify_source_receipt(self.receipt, self.root)

    def test_asset_sources_and_pins_are_part_of_the_verified_source(self):
        for name in ('web-ui/app.ts', 'shared/registry.json', 'locales/en.json',
                     'scripts/build.mjs', 'tools/product-source.json', 'package-lock.json'):
            with self.subTest(name=name):
                source = self.root / name
                source.parent.mkdir(exist_ok=True)
                source.write_text('changed')
                with self.assertRaisesRegex(ValueError, name):
                    verify_source_receipt(self.receipt, self.root)
                if name in ROOT_FILES:
                    source.write_text(name)
                else:
                    source.unlink()

    def test_style_modules_are_part_of_the_verified_source(self):
        style = self.root / 'styles/default/chat/layout.rs'
        style.parent.mkdir(parents=True)
        style.write_text('pub fn layout() {}')
        with self.assertRaisesRegex(ValueError, 'styles/default/chat/layout.rs'):
            verify_source_receipt(self.receipt, self.root)

    def test_empty_partial_or_failed_receipts_cannot_authorize_packaging(self):
        for overrides in [dict(passed=False), dict(sourceUnchangedDuringVerification=False),
                          dict(sourceUnchangedDuringVerification=None), dict(sourceHashes={}),
                          dict(sourceHashes={'core/kit/src/lib.rs': self.receipt['sourceHashes']['core/kit/src/lib.rs']})]:
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                verify_source_receipt({**self.receipt, **overrides}, self.root)

    def test_build_outputs_are_excluded_but_new_tool_sources_are_included(self):
        output = self.root / 'tools/source-index/target/debug/index'
        output.parent.mkdir(parents=True)
        output.write_bytes(b'binary')
        verify_source_receipt(self.receipt, self.root)
        source = self.root / 'tools/source-index/src/main.rs'
        source.parent.mkdir()
        source.write_text('fn main() {}')
        with self.assertRaisesRegex(ValueError, 'main.rs'):
            verify_source_receipt(self.receipt, self.root)
