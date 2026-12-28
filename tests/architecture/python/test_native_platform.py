import unittest

from native_platform import violation


class PlatformViews(unittest.TestCase):
    def test_only_desktop_presentation_may_import_gpui(self):
        src = "use gpui::Window;"
        self.assertIsNone(violation("desktop/app/src/platform/views/screen.rs", src))
        for worker in [
            "desktop/app/src/platform/screen/mod.rs",
            "shared/rust/platform/src/platform/views/screen.rs",
            "shared/rust/platform/src/platform/window_capture.rs",
            "src/platform/views/screen.rs",
        ]:
            with self.subTest(worker=worker):
                self.assertTrue(violation(worker, src))
                self.assertTrue(violation(worker, "use gpui_kit::App;"))
                self.assertTrue(violation(worker, "use crate::features::settings;"))

    def test_desktop_views_cannot_implement_a_capture_sdk_or_connection(self):
        for source in [
            "use objc2_app_kit::NSWindow;",
            "use windows::Win32;",
            "use po_client::cloud_access::account;",
            'extern "C" { fn snapshot(); }',
            "use crate::app::Shell;",
            "use reqwest::Client;",
        ]:
            with self.subTest(source=source):
                self.assertTrue(violation("desktop/app/src/platform/views/capture.rs", source))
