"""Component-level rules shared by the UI guard and mutation tests."""
import re
import rust_paths

REQUIRED = {
    "desktop/app/src/app/agent_sidebar/path_groups.rs": (r"\bbuilder\s*\.\s*group_heading_height\s*\(",
                                                        "use cached path heading geometry"),
    "desktop/app/src/app/agent_sidebar/strategies.rs": (r"\bbuilder\s*\.\s*group_heading_height\s*\(",
                                                       "use cached saved group geometry"),
    "desktop/app/src/app/agent_sidebar/renderer.rs": (r"\bresolve_path_heading\s*\(",
                                                     "include heading geometry in the list cache key"),
    "desktop/app/src/app/agent_sidebar/list.rs": (r"\.pt\s*\(\s*px\s*\(\s*\w+\.margin_top\s*\)",
                                                 "paint the cached heading margin"),
    "desktop/ui/src/ui/appearance.rs": (r"set_compact_agent_type\s*\(\s*self\.agent_stage\s*\)",
                                       "only the Agent stage selects compact type"),
    "desktop/app/src/features/agent_bench/pane.rs": (r"\.h\s*\(\s*px\s*\(\s*metrics\.header_height\s*\)\s*\)",
                                                    "draw the resolved pane header"),
    "desktop/app/src/features/agent_bench/view.rs": (r"\bheight\s*-\s*metrics\.header_height\b",
                                                    "reserve the resolved pane header"),
    "desktop/app/src/app/right_sidebar/context_drawer/header.rs": (r"\bresolve_drawer\s*\(",
                                                                   "read drawer divider and typography from Skin"),
}


APP = "desktop/app/src/"
VISUAL_DIRS = ("features/chat_session/ui", "app/agent_sidebar", "app/agent_bench",
               "features/agent_bench", "app/right_sidebar", "features/cloud/screen/ui",
               "features/terminal", "app/overview")
VISUAL_PREFIXES = tuple(APP + name + "/" for name in VISUAL_DIRS)
VISUAL_LITERAL = re.compile(
    r"\.(?:rounded|gap(?:_[xy])?|[pm][trblxy]?|text_size|line_height)"
    r"\s*\(\s*px\s*\(\s*[+-]?\s*\d"
    r"|\.(?:gap|[pm][trblxy]?)_[1-9]\d*\s*\("
    r"|\brgba?\s*\(\s*0x"
)
FIXED_CONTROL = re.compile(
    r"\.(?:size|with_size|stroke|w|h|max_w|min_w|rounded_[tblr]|rounded_top|border)"
    r"\s*\(\s*(?:px\s*\(\s*)?[+-]?\s*\d"
)
# A transparent layer is useful for hit targets. Other tint weights,
# including inline dark/light branches, must come from the active style.
FIXED_TINT = re.compile(
    r"\b(?:alpha|mix|fade)\s*\((?:[^();{}]|\([^()]*\))*?,\s*(?:if\b[^;{}]*\{\s*)?"
    r"(?!0(?:\.0*)?\s*[,)]|0(?:\.0*)?\s*\})[+-]?\d"
)


def violations(path, source):
    paint = path.startswith((APP + "app/right_sidebar/", APP + "app/overview/")) or path == "desktop/ui/src/theme/drawer.rs"
    visual = paint or path.startswith(VISUAL_PREFIXES)
    selection = path.endswith("/features/ui_templates/mod.rs")
    if (path not in REQUIRED and not visual and not selection
            and not path.endswith(("/app/appearance.rs", "/app/command/pump.rs"))
            and not re.search(r"groups?_by_path|spacing\s*\(\s*\)\s*\.\s*group|set_compact_agent_type", source)):
        return
    code = rust_paths.strip(source, keep_lines=True)
    if visual:
        for m in VISUAL_LITERAL.finditer(code):
            line = code.count("\n", 0, m.start()) + 1
            yield f"{path}:{line}: declare visual defaults in styles/default"
    if paint:
        for m in re.finditer(r"\.text_(?:xs|sm|base|lg|xl|2xl|3xl)\s*\(\s*\)", code):
            line = code.count("\n", 0, m.start()) + 1
            yield f"{path}:{line}: use a typography role"
        for m in FIXED_CONTROL.finditer(code):
            line = code.count("\n", 0, m.start()) + 1
            yield f"{path}:{line}: use a style role for control geometry"
        for m in FIXED_TINT.finditer(code):
            line = code.count("\n", 0, m.start()) + 1
            yield f"{path}:{line}: use a style role for colour weights"
    if selection:
        # String literals become "" after stripping comments and test code.
        body = re.search(r"\bfn\s+selected_visuals\b[^{]*\{(.*?)(?:\n\}|\Z)", code, re.S)
        if body and re.search(r'(?:==|!=|=>)\s*""|""\s*(?:==|!=|=>)|\.conversation\s*=|\bdefault_conversation_type\b', body[1]):
            yield f"{path}: inherit the selected style's reading scale without special-casing an ID"
    if path in REQUIRED:
        pattern, message = REQUIRED[path]
        if not re.search(pattern, code):
            yield f"{path}: {message}"
    if path.endswith(("/app/appearance.rs", "/app/command/pump.rs")) and re.search(
            r"\bexplorer_width\s*(?:==|!=)|(?:==|!=)\s*(?:\w+\.)?explorer_width\b", code):
        yield f"{path}: use the explicit width preference and pane change, never infer resize intent"
    if path.endswith(("/agent_sidebar/path_groups.rs", "/agent_sidebar/strategies.rs")) and re.search(
            r"\bSUBHEADING_HEIGHT\s*\+|\.mt\s*\(\s*px\s*\(\s*visuals::spacing", code):
        yield f"{path}: do not add a second grouped heading margin"
    if path.endswith("/agent_sidebar/rail.rs") and re.search(
            r"\.busy\s*\((?!\s*\w+\.working\s*\(\s*\)\s*,)", code):
        yield f"{path}: both computer cursors indicate executing work independently of badges"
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
