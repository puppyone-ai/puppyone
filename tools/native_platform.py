"""Enforce the divide between headless workers and GPUI presentation adapters."""
import re


def violation(physical_path: str, source: str):
    # The virtual src/platform tree merges multiple crates. Check the real
    # owner, so a worker cannot opt into a UI dependency by naming itself views.
    if physical_path.startswith("desktop/app/src/platform/views/"):
        if re.search(
            r"\b(?:objc2\w*|core_foundation\w*|libc|windows|wry|egui|reqwest|"
            r"po_client|po_server\w*)\s*::|crate::(?:features|app)\b|extern\s+\x22C\x22",
            source,
        ):
            return "desktop platform view must delegate OS calls and business operations"
    elif re.search(r"\b(?:gpui(?:_kit)?|wry|egui)\s*::|crate::(?:features|app)\b", source):
        return "platform worker depends on presentation"
    return None
