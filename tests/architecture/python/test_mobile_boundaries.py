"""Keep both native presentation layers independent from UniFFI services."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "mobile/tools"))
from bridge_boundaries import bridge_handles, check_view, source_code
from check_android_structure import check_file
sys.path.pop(0)


class MobileBoundaries(unittest.TestCase):
    def test_objects_come_from_rust_without_generated_files(self):
        self.assertTrue({
            'Mobile', 'LiveChatProtocol', 'LiveScreenInterface', 'ServerAgentCatalog',
            'MobileAgents', 'MobileFileWatchProtocol', 'MobileFileEdit', 'SharedFolder',
            'AccessDeviceInterface', 'ServerAgentFeedProtocol', 'ServerHistoryFeed',
        } <= bridge_handles())
        self.assertNotIn('VersionInfo', bridge_handles())

    def test_comments_and_plain_text_are_not_calls(self):
        for lang, text in (
            ('swift', r'''// store.core
                /* a /* nested */ Mobile */
                let s = #"live.readUpdate() \#n"# + "\".revoke()"
                let t = """
                hold LiveChatProtocol in an example
                """
                store.send()
                '''),
            ('kt', r'''/* /* */ foo.revoke() */
                val c = '\''
                val value = "\${store.core}"
                val prompt = """Core.start // LiveChat
                store.backend"""
                store.send()
                '''),
        ):
            with self.subTest(lang):
                masked = source_code(text, lang)
                self.assertEqual(len(masked), len(text))
                self.assertEqual(masked.index('store.send'), text.index('store.send'))
                self.assertEqual(masked.count('\n'), text.count('\n'))
                self.assertEqual([], check_view(masked, Path('ui')))

    def test_interpolation_preserves_calls_but_hides_nested_literals(self):
        for lang, text in (
            ('swift', r'''let s = #"""ignored Mobile
            \#(render("store.core", handle.readUpdate()))"""#'''),
            ('kt', '''val s = """ignored Mobile
            ${render("store.core") { handle.readUpdate() }}"""'''),
        ):
            with self.subTest(lang):
                self.assertEqual(
                    ['ui:2: dispatch readUpdate through a feature controller'],
                    check_view(source_code(text, lang), Path('ui')),
                )

    def test_handles_imports_method_references_and_aliases(self):
        for code in ('typealias Connection = LiveChatProtocol', 'let fn = service?.nextAgents', 'feed.nextHistory()',
                     'let handle: any ChatHandle', 'let cli: any CloudAgentService', 'store?\n /* comment */ .core',
                     'let action = { card.revoke() }', 'store.backend.files', 'Core.start()'):
            with self.subTest(code):
                self.assertTrue(check_view(source_code(code, 'swift'), Path('Features/W.swift')))
        for code in ('import uniffi.po_mobile.Mobile as Connection', 'import uniffi.po_mobile.*',
                     'val start = Core::start', 'val action = card::revoke', 'foo?.`readFile`()',
                     'val client: LiveChatInterface?', 'SampleData.load()', 'store.isSample',
                     'store.personalAgents?.call()', 'service\n .nextAgents()'):
            with self.subTest(code):
                self.assertTrue(check_file(code, Path('main/ui/Chat.kt')))
                self.assertTrue(check_file(code, Path('main/MainActivity.kt')))

    def test_presentation_values_frame_callbacks_and_feature_intents_are_allowed(self):
        allowed = '''import androidx.core.net.toUri
            import uniffi.po_mobile.VersionInfo
            store.cloudAgents.select(row)
            if (store.capabilities.cloudAgents) store.send()
            feed.selectDisplay(display)
            render(frame, FileContent, ScreenState, MdBlockInfo, parseMarkdown(text))
        '''
        self.assertEqual([], check_file(allowed, Path('main/ui/Chat.kt')))
        self.assertEqual([], check_view(source_code(allowed, 'swift'), Path('Features/File.swift')))

    def test_controllers_can_consume_services_but_cannot_depend_on_views(self):
        path = Path('main/model/Store.kt')
        self.assertEqual([], check_file('private val core: Mobile? = null', path))
        self.assertTrue(check_file('val core: Mobile? = null', path))
        self.assertTrue(check_file('val cli: uniffi.po_mobile.MobileAgentsInterface?', path))
        self.assertTrue(check_file('import ai.puppyone.mobile.ui.SomeView', path))
