"""Component-level rules shared by the UI guard and mutation tests."""
import re
import rust_paths

REQUIRED = {
    "desktop/ui/src/ui/appearance.rs": (r"set_compact_agent_type\s*\(\s*self\.agent_stage\s*\)",
                                       "only the Agent stage selects compact type"),
    "desktop/app/src/features/agent_bench/pane.rs": (r"\.h\s*\(\s*px\s*\(\s*metrics\.header_height\s*\)\s*\)",
                                                    "draw the resolved pane header"),
    "desktop/app/src/features/agent_bench/view.rs": (r"\bheight\s*-\s*metrics\.header_height\b",
                                                    "reserve the resolved pane header"),
}


def violations(path, source):
    if (path not in REQUIRED and "/right_sidebar/" not in path
            and not path.endswith(("/agent_sidebar/rail.rs", "/agent_sidebar/card_row.rs"))
            and not re.search(r"groups?_by_path|spacing\s*\(\s*\)\s*\.\s*group|set_compact_agent_type", source)):
        return
    code = rust_paths.strip(source, keep_lines=True)
    if path.startswith("desktop/app/src/app/right_sidebar/"):
        for m in re.finditer(r"\.text_(?:xs|sm|base|lg|xl|2xl|3xl)\s*\(\s*\)", code):
            line = code.count("\n", 0, m.start()) + 1
            yield f"{path}:{line}: use a typography role in the drawer"
    if path in REQUIRED:
        pattern, message = REQUIRED[path]
        if not re.search(pattern, code):
            yield f"{path}: {message}"
    if path.endswith("/agent_sidebar/rail.rs") and re.search(r"\.(?:tile_size|mark_size)\b", code):
        yield f"{path}: read resolved tile dimensions from Skin"
    if path.endswith("/agent_sidebar/card_row.rs") and re.search(r"\.states\b", code):
        yield f"{path}: read resolved chat card states from Skin"
    if not path.endswith("/features/ui_templates/mod.rs"):
        if (re.search(r"\bgroup_by_path\b", code)
                or "/agent_sidebar/" not in path and re.search(r"\bgroups_by_path\b", code)):
            yield f"{path}: path grouping belongs to the sidebar projection"
    if re.search(r"\bspacing\s*\(\s*\)\s*\.\s*group\b", code):
        yield f"{path}: use a component spacing role"
