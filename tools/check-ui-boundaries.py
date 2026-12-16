#!/usr/bin/env python3
"""Early guard for the extracted native kit, not a replacement for crate APIs.
The GPUI shell retains its existing Web content adapter and Rust storage authority.
"""
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_paths  # noqa: E402
import source_view  # noqa: E402

# The rules name files in the one logical src/ tree; see source_view.py.
real_root = Path(__file__).resolve().parents[1]
root = source_view.view(real_root)
errors = []

# Guard migrated design choices without classifying layout bounds, animation
# timing, minimum hit areas or viewport math as author-facing style values.
def check_style_ownership():
    app = real_root / "desktop/app/src"
    chat = app / "features/chat_session/ui"
    # Keep the guard narrower than a ban on numbers. Real viewport
    # constraints, interaction targets and animation math stay in the host.
    visual_literal = re.compile(
        r"\.(?:rounded|gap(?:_[xy])?|[pm][trblxy]?|text_size|line_height)"
        r"\s*\(\s*px\s*\(\s*[+-]?\s*\d"
        r"|\.(?:gap|[pm][trblxy]?)_[1-9]\d*\s*\("
        r"|\brgba?\s*\(\s*0x"
    )
    for folder in (chat, app / "app/agent_sidebar", app / "app/agent_bench",
                   app / "features/agent_bench", app / "app/right_sidebar",
                   app / "features/cloud/screen/ui", app / "features/terminal"):
        paths = sorted(folder.rglob("*.rs"))
        if not paths:
            errors.append(f"{folder.relative_to(real_root)}: missing style ownership scope")
        for path in paths:
            text = path.read_text(encoding="utf-8")
            code = re.sub(r"//[^\n]*", "", text)
            for found in visual_literal.finditer(code):
                line = code.count("\n", 0, found.start()) + 1
                errors.append(f"{path.relative_to(real_root)}:{line}: declare visual defaults in styles/default")
    # Icon sizes, strokes and colour weights in the two composers and sidebar.
    # Keep pointer geometry, animation math and the rest of the app out of this rule.
    paint = re.compile(
        r"\.(?:with_size|size)\s*\(\s*px\s*\(\s*\d"
        r"|\.stroke\s*\(\s*\d"
        r"|\b(?:alpha|mix)\s*\([^;{}]*?,\s*\d+\.\d*\s*[,)]"
        r"|\b0x[0-9a-fA-F]{6,8}\b"
    )
    for path in (*sorted((app / "app/agent_sidebar").rglob("*.rs")),
                 app / "app/agent_bench/attachments.rs", chat / "composer/attachments.rs"):
        code = rust_paths.strip(path.read_text(encoding="utf-8"))
        for found in paint.finditer(code):
            line = code.count("\n", 0, found.start()) + 1
            errors.append(f"{path.relative_to(real_root)}:{line}: read the active Rust style for icons and tints")
    for path in (app / "features/ui_templates").rglob("*.rs"):
        if re.search(r"\bclassic(?:_grid)?\s*\(", path.read_text(encoding="utf-8")):
            errors.append(f"{path.relative_to(real_root)}: inherit the compiled Default")
    literal = r"\.(?:rounded|p[trblxy]?|gap)\s*\(\s*px\s*\(\s*\d|\.border_[124]\("
    for path, start, end in [
        (chat / "transcript/user_message.rs", "let bubble = v_flex()", ".bg(if is_teammate"),
        (chat / "pickers/session_menu.rs", "pub fn composer_prompt(", "pub fn composer_action_well("),
        (app / "app/right_sidebar/context_drawer/header.rs", 'id("inspector-drawer-header")', ".child(computer_chip)"),
        (app / "app/right_sidebar/files_browser/views.rs", 'id("ade-files-toolbar")', ".items_center()"),
    ]:
        text = path.read_text(encoding="utf-8")
        if start not in text or end not in text.split(start, 1)[-1]:
            errors.append(f"{path.relative_to(real_root)}: review the style ownership guard after moving the view")
        elif re.search(literal, text.split(start, 1)[1].split(end, 1)[0]):
            errors.append(f"{path.relative_to(real_root)}: declare frame defaults in styles/default")
    terminal = app / "features/terminal"
    for path in (terminal / "model.rs", terminal / "view/input.rs", terminal / "view/mod.rs"):
        if re.search(r"\bPAD_(LEFT|TOP|RIGHT|BOTTOM)\b", path.read_text(encoding="utf-8")):
            errors.append(f"{path.relative_to(real_root)}: measure inside the terminal template frame")
    theme = (real_root / "desktop/ui/src/theme.rs").read_text(encoding="utf-8")
    for name in ("machine_mark", "computer_mark_body", "sidebar_machine_ink", "location_ink",
                 "sidebar_nav_overlay", "sidebar_card_minimap_fill", "space_mark_letter"):
        body = re.search(rf"\bfn {name}\b.*?\n\}}", theme, re.S)
        if not body or re.search(r"\b(?:0x[\da-fA-F]{6,8}|0\.\d+)\b", rust_paths.strip(body[0])):
            errors.append(f"desktop/ui/src/theme.rs: resolve {name} from the active Rust style")
    for key in ("sidebar_divider", "shell_divider", "scrollbar_thumb", "scrollbar_thumb_hover"):
        if re.search(rf"\b{key}\s*[:=]\s*(?:alpha|mix)\(", theme):
            errors.append(f"desktop/ui/src/theme.rs: resolve {key} before projecting the palette")


check_style_ownership()
# Window::draw returns an explicit frame-arena cleanup token. Discarding it
# retains the rendered element tree, invalidating teardown tests and excluding
# cleanup from frame benchmarks. The production event loop clears this token.
for path in (root / "src").rglob("*.rs"):
    if re.search(r"\blet\s+_\s*=\s*(?:w|window)\.draw\(\w+\)\s*;", path.read_text(encoding="utf-8")):
        errors.append(f"{path.relative_to(root)}: clear the Window::draw frame arena")

# UI primitives, the component library and the native text input (ui::input).
primitives = list((root / "src/ui").rglob("*.rs"))
for path in primitives:
    source = path.read_text(encoding="utf-8")
    for pattern, message in [
        (r"\b(?:wry|rfd|cap_std|muda|tokio)\s*::", "native authority/runtime imported by a UI primitive"),
        (r"\bstd\s*::\s*(?:fs|process|thread|net)\b", "I/O or worker ownership inside a UI primitive"),
        # String, file-glyph, product-asset, type/font catalogs, the provider
        # registry (ADR-025), the font configuration and pure platform
        # conventions/window/os hooks are leaf data modules UI may read.
        (r"crate\s*::\s*(?!ui\b|theme\b|localization\b|file_kind\b|asset_catalog\b|provider_catalog\b|typography\b|platform\s*::\s*(?:conventions|window|os|fonts)\b)\w+",
         "reverse dependency from UI into composition/features"),
        (r"\b(?:rgb|rgba|hsla)\s*\(", "local palette instead of semantic theme input"),
    ]:
        if re.search(pattern, source):
            errors.append(f"{path.relative_to(root)}: {message}")

# Asset data must not grow an application/renderer dependency. Tests may
# verify that the separate GPUI asset adapter embeds each catalog entry.
asset_model = (root / 'src/asset_catalog.rs').read_text(encoding="utf-8").split('#[cfg(test)]')[0]
if re.search(r'\bgpui\s*::|crate::(?:assets|features|app)|\bstd::(?:fs|process|thread)', asset_model):
    errors.append('src/asset_catalog.rs: catalog data depends on composition/rendering')

# Product meanings have one typed registry entry. Views must not select an
# old concrete drawing (the asset adapter retains aliases for compatibility).
product_drawing = re.compile(r'(?:Icon::new|\.icon|\.path)\(\s*"(?:icons/)?(?:house(?:-compact)?|folder(?:-closed|-open)?|laptop|cloud(?:-off|-upload)?|tree-disclosure(?:-open)?|disclosure)(?:\.svg)?"')
for base in ['src/app','src/features','src/ui']:
    for path in (root/base).rglob('*.rs'):
        if product_drawing.search(path.read_text(encoding="utf-8")):
            errors.append(f'{path.relative_to(root)}: use ProductIcon registry, not a concrete product drawing')

# Workspace consumers use the admitted handle/ports, never the concrete local
# adapter. Relative paths in the single-root tree are not ambient OS grants.
for relative in ['src/workspace/contracts.rs', 'src/workspace/ports.rs']:
    source = (root / relative).read_text(encoding="utf-8")
    if re.search(r'\b(?:gpui|cap_std|reqwest|tokio)\s*::|\bstd\s*::\s*(?:fs|net|thread|process)|crate::(?:app|features)', source):
        errors.append(f'{relative}: provider contract owns an implementation/UI dependency')
for relative in ['src/documents/mod.rs', 'src/app/explorer', 'src/features/create_new', 'src/file_bench/host', 'src/file_bench/viewers']:
    base = root / relative
    paths = base.rglob('*.rs') if base.is_dir() else [base]
    for path in paths:
        rel_posix = path.relative_to(root).as_posix()
        if (
            path.name == 'tests.rs'
            or path.name.endswith('_tests.rs')
            or 'tests' in path.parts
            or rel_posix.startswith('src/file_bench/viewers/markdown/platform/brokers/')
            or rel_posix.startswith('src/file_bench/viewers/markdown/platform/policy/')
            or rel_posix == 'src/file_bench/viewers/csv/preferences.rs'
        ):
            continue
        source = path.read_text(encoding="utf-8")
        # An explicit inner cfg makes the entire module test-only, including
        # real filesystem fixtures in sibling *_tests.rs modules. Do not infer
        # this from a filename: production files remain checked.
        if re.match(r'\s*#!\[cfg\(test\)\]', source):
            continue
        source = source.split('#[cfg(test)]')[0]
        if re.search(r'workspace::local|cap_std\s*::|std\s*::\s*fs\b', source):
            errors.append(f'{path.relative_to(root)}: workspace consumer bypasses provider authority')

# Installation discovery inspects executables only: it never reads or changes
# an Agent's activity Hook enrollment (`detects local Agents without reading or
# changing activity Hook enrollment`).
discovery = list((root / 'src/agent/tooling/installation').rglob('*.rs')) + [
    root / 'src/agent/host/installation_host.rs',
    root / 'src/features/local_agents/discovery.rs',
]
for path in discovery:
    if re.search(r'\bagent_activity\b', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: installation discovery touches Hook enrollment')

# Native auth has one credential/transport owner, outside presentation. Only
# features/cloud/account.rs projects public snapshots and opens validated URLs.
for path in (root / 'src/cloud/auth').rglob('*.rs'):
    if re.search(r'\bgpui\s*::|crate::(?:features|app|ui)', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: auth authority depends on presentation')
for base in ['src/features/settings/main', 'src/app']:
    paths = [root / base] if (root / base).is_file() else (root / base).rglob('*.rs')
    for path in paths:
        source = path.read_text(encoding="utf-8").split('#[cfg(test)]')[0]
        if re.search(r'\b(?:access_token|refresh_token|code_verifier)\b|bearer_auth|security_framework::|cloud::auth::(?:Broker|http|store)', source):
            errors.append(f'{path.relative_to(root)}: account view bypasses the public auth projection')

# The first-publication service (like `cloud::auth`) owns Git, keychain and its
# journal; it never depends on presentation or reads credentials itself.
for path in (root / 'src/cloud/publication').rglob('*.rs'):
    if path.name == 'tests.rs':
        continue
    source = path.read_text(encoding="utf-8")
    if re.search(r'\bgpui\s*::|crate::(?:features|app|ui|file_bench)|bearer_auth|\b(?:access_token|refresh_token)\b|reqwest::(?:Client|RequestBuilder|blocking)', source):
        errors.append(f'{path.relative_to(root)}: publication service depends on presentation or credentials')

# Live Cloud files consume admitted auth transport, not credentials, a private
# HTTP client, local mirrors or a second presentation/save owner.
for path in (root / 'src/workspace/cloud').rglob('*.rs'):
    if path.name == 'tests.rs':
        continue
    source = path.read_text(encoding="utf-8")
    if re.search(r'\b(?:gpui|cap_std|security_framework)\s*::|crate::(?:features|app|ui|file_bench)|bearer_auth|\b(?:access_token|refresh_token)\b|reqwest::(?:Client|RequestBuilder|blocking)|std::(?:fs|process|net)', source):
        errors.append(f'{path.relative_to(root)}: live Cloud adapter bypasses its authority/port boundary')

# The retired Markdown prototype must not come back.
if (root / "src/native_editor").exists():
    errors.append("src/native_editor: retired prototype editor remains")
for path in (root / "src").rglob("*.rs"):
    if re.search(r"\b(?:egui|eframe|wgpu)\s*::", path.read_text(encoding="utf-8")):
        errors.append(f"{path.relative_to(root)}: retired UI framework import")
for manifest in [root / "Cargo.toml", *sorted((root / 'crates').glob('*/Cargo.toml'))]:
    text = manifest.read_text(encoding="utf-8")
    if "gpui-kit-markdown-editor" in text:
        errors.append(f"{manifest.relative_to(root)}: independent editor dependency is excluded")
    kit = re.findall(r'^gpui-kit\s*=([^\n]+)', text, re.M)
    if (manifest == root / 'Cargo.toml' and not kit) or any('"=0.8.0"' not in dep for dep in kit):
        errors.append(f"{manifest.relative_to(root)}: public Kit dependency must stay pinned")
    if re.search(r"^(?:egui|eframe|egui_extras|wgpu)\s*=", text, re.M):
        errors.append(f"{manifest.relative_to(root)}: retired UI framework dependency")
for path in (root / 'src/platform').rglob('*.rs'):
    if re.search(r'\b(?:gpui|wry|egui)\s*::|crate::features', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: platform worker depends on presentation')
# Application identity policy (`application-identity.mjs`) stays pure of OS/UI
# adapters, while Dock icon / dev-bundle assembly lives in `app_icon.rs` rather
# than Finder/desktop launch helpers (`desktop.rs`).
app_identity_src = (root / 'src/platform/application_identity.rs').read_text(encoding="utf-8").split('#[cfg(test)]')[0]
if re.search(r'\b(?:gpui|objc2|objc2_app_kit|objc2_foundation)\s*::|\bstd\s*::\s*(?:fs|process|net|thread)\b', app_identity_src):
    errors.append('src/platform/application_identity.rs: application identity contract owns OS/UI side effects')
desktop_dir = root / 'src/platform/desktop'
desktop_files = list(desktop_dir.rglob('*.rs')) if desktop_dir.is_dir() else [root / 'src/platform/desktop.rs']
for desktop_file in desktop_files:
    if not desktop_file.is_file():
        continue
    desktop_src = desktop_file.read_text(encoding="utf-8").split('#[cfg(test)]')[0]
    if re.search(r'\b(?:NSImage|setApplicationIconImage|CFBundleIconFile)\b', desktop_src):
        errors.append(f'{desktop_file.relative_to(root)}: Dock icon or bundle assembly belongs in src/platform/app_icon.rs')
for path in (root / 'src/features/agent_bench').rglob('*.rs'):
    if re.search(r'\bstd\s*::\s*(?:fs|process)|platform::git|source_control::', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: workbench topology owns a feature operation')
for path in (root / 'src/agent').rglob('*.rs'):
    if re.search(r'\b(?:gpui|wry)\s*::|crate::features', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: Agent host depends on presentation')
for folder in [
    'src/features/session_ports/local/domain',
    'src/features/session_ports/local/engine',
    'src/features/chat_session/domain',
]:
    for path in (root / folder).rglob('*.rs'):
        if re.search(r'\bgpui\s*::|\bstd\s*::\s*(?:fs|process)|runtimes::|transports::|infrastructure::', path.read_text(encoding="utf-8")):
            errors.append(f'{path.relative_to(root)}: Agent application/domain depends on a platform adapter')
def fixture(path):
    """Tests and the pixel lab's recorded fixtures may spell out JSON."""
    return 'tests' in path.parts or path.name in ('tests.rs', 'fixture.rs', 'fixtures.rs', 'lab.rs')
for path in (root / 'src/features/chat_session/ui').rglob('*.rs'):
    if fixture(path):
        continue
    source = path.read_text(encoding="utf-8").split('#[cfg(test)]')[0]
    if re.search(r'json!|\["(?:method|params|threadId|turnId)"\]|runtimes::|transports::', source):
        errors.append(f'{path.relative_to(root)}: Agent view owns wire protocol handling')
# The Agent window works on the contract's types (`agent::contract::dto`,
# `agent::contract::protocol`); JSON stays in the contract, and in the Cloud
# Agent's API client.
window_agent = ['src/features/desktop_agent', 'src/features/chat_session', 'src/features/session_ports/local']
for folder in window_agent:
    for path in (root / folder).rglob('*.rs'):
        if fixture(path):
            continue
        source = path.read_text(encoding="utf-8").split('#[cfg(test)]')[0]
        if re.search(r'serde_json|\bValue\b|json!|contract::js', source):
            errors.append(f'{path.relative_to(root)}: Agent window code handles JSON instead of the contract types')
# The right workbench (`AuxiliaryWorkbenchPanel` over `ProjectWorkbenchStore`)
# hosts contributions' items and never names one: the shell's launcher creates
# Agent chats, terminals and hosted chats (`renderLauncher`, contributions).
contribution_feature = re.compile(
    r'(?:features\s*::\s*|super\s*::\s*)(?:desktop_agent|terminal|cloud|local_agents)\b')
for path in (root / 'src/features/agent_bench').rglob('*.rs'):
    if fixture(path):
        continue
    source = re.sub(r'//[^\n]*', '', path.read_text(encoding="utf-8").split('#[cfg(test)]')[0])
    if contribution_feature.search(source):
        errors.append(f'{path.relative_to(root)}: the workbench names a contribution; the shell composes it')
# Provider neutrality (`check-agent-architecture.mjs`): only a runtime
# implementation, a concrete adapter layer, the composition root or a
# migration edge names a concrete Agent; the Agent window names none outside
# its views.
provider_name = re.compile(r'\b(?:opencode|codex|claude(?:\s+code)?|cursor\s+(?:cli|runtime))\b', re.I)
def code(path):
    """Source without comments or its test module."""
    source = path.read_text(encoding="utf-8").split('#[cfg(test)]')[0]
    return re.sub(r'/\*.*?\*/', '', re.sub(r'//[^\n]*', '', source), flags=re.S)
agent_concrete = {'runtimes', 'tooling', 'storage', 'protocols', 'security', 'transports'}
for path in (root / 'src/agent').rglob('*.rs'):
    rel = path.relative_to(root / 'src/agent')
    if fixture(path) or rel.parts[0] in agent_concrete or rel.as_posix() in ('host/create_agent_runtime_host.rs', 'host/provider_registry.rs', 'host/provider_registry_tests.rs', 'contract/provider_catalog.rs'):
        continue
    if provider_name.search(code(path)):
        errors.append(f'{path.relative_to(root)}: names a concrete runtime outside a runtime implementation, composition root or migration edge')
for folder in window_agent:
    for path in (root / folder).rglob('*.rs'):
        if fixture(path):
            continue
        if provider_name.search(code(path)):
            errors.append(f'{path.relative_to(root)}: names a concrete runtime; chat_session and desktop_agent are provider-neutral')
# Shared chat presentation (`features/chat_session`) and Local Host driver
# (`features/desktop_agent`) are host-neutral: Cloud composes `chat_session`
# and NEVER reaches into `desktop_agent`; neither `chat_session` nor
# `desktop_agent` imports `features::cloud` (outside tests).
hosted_agent = re.compile(r'features\s*::\s*cloud\b|workspace\s*::\s*cloud\s*::\s*agent\b')
for folder in window_agent:
    for path in (root / folder).rglob('*.rs'):
        if fixture(path):
            continue
        if hosted_agent.search(code(path)):
            errors.append(f'{path.relative_to(root)}: shared chat/local-host code imports features::cloud; depend on AgentSessionPort instead')
# One path for every chat: the chat (`features/chat_session`) reaches every
# machine through its session client and `AgentSessionPort`, never a
# machine's adapter (`features/session_ports`) or engine (`desktop_agent`);
# only its tests and recorded fixtures build one.
machine_side = re.compile(r'features\s*::\s*(?:session_ports|desktop_agent)\b')
for path in (root / 'src/features/chat_session').rglob('*.rs'):
    if fixture(path):
        continue
    if machine_side.search(code(path)):
        errors.append(f'{path.relative_to(root)}: the chat reaches a machine only through its session client; depend on AgentSessionPort, not an adapter')
local_driver = re.compile(r'features\s*::\s*desktop_agent\b')
for path in (root / 'src/features/cloud').rglob('*.rs'):
    if local_driver.search(code(path)):
        errors.append(f'{path.relative_to(root)}: features/cloud must not import features::desktop_agent; import shared chat types from features::chat_session')
# The window reaches the Agent host through its public surface: the
# contract and its error, the host handle, product identities and the local
# inventory (`connections`), model connections and tasks. An infrastructure
# adapter may reach a runtime's services; tests and fixtures reach anything.
# The Agent window's views see the contract alone.
agent_surface = {'contract', 'agent_error', 'host', 'connections', 'model_connections', 'tasks'}
agent_module = re.compile(r'crate\s*::\s*agent\s*::\s*(\w+)')
for path in [*(root / 'src/features').rglob('*.rs'), *(root / 'src/app').rglob('*.rs')]:
    if fixture(path) or 'infrastructure' in path.parts or path.stem == 'infrastructure':
        continue
    for found in agent_module.finditer(code(path)):
        if found.group(1) not in agent_surface:
            errors.append(f'{path.relative_to(root)}: reaches the Agent host\'s {found.group(1)}; use its public surface')
for path in (root / 'src/features/chat_session/ui').rglob('*.rs'):
    if fixture(path):
        continue
    for found in agent_module.finditer(code(path)):
        if found.group(1) != 'contract':
            errors.append(f'{path.relative_to(root)}: a chat_session UI view reads agent::{found.group(1)}; views see the contract only')
# Features are reached through their facades (`features/<name>/mod.rs`):
# their modules are private, but for the few public API modules below, and
# nothing names another feature's internals.
facade_modules = {'cloud': {'account'}}
for folder in (root / 'src/features').iterdir():
    if folder.is_dir():
        for name in rust_paths.submodules(root, folder.name, public=True) - facade_modules.get(folder.name, set()):
            errors.append(f'src/features/{folder.name}/mod.rs: `pub mod {name}` exposes internals; export its items')
for path, name in rust_paths.deep_feature_imports(root):
    errors.append(f'{path}: names another feature\'s internals ({name}); use its facade')
# Render only reads (`Shell::render`, `Explorer`, `Workbench`,
# `DocumentEditor` and every other view): state changes in events,
# commands and subscriptions, not while a frame is drawn. Listeners and
# deferred callbacks inside a render body run later and are skipped.
render_writes = re.compile(r'\.update(?:_in)?\(|\.emit\(|\bsync_\w+\(|\bguard_\w+\(|\bpersist\(')
for base in ['src/app', 'src/features', 'src/file_bench']:
    for path in (root / base).rglob('*.rs'):
        if fixture(path):
            continue
        for view, body in rust_paths.render_bodies(rust_paths.strip(path.read_text(encoding="utf-8"))):
            for found in render_writes.finditer(rust_paths.without_closures(body)):
                errors.append(f'{path.relative_to(root)}: {view}::render writes state ({found.group(0)})')
# The Shell composes: its fields, construction and assembly in
# `app/mod.rs` (at most 800 lines), its command routing, event handling and
# document pump in `app/command/`; the window's parts are their own
# entities. The dev-capture scenario driver, the Homepage and Cloud screen
# lab fixtures and tests are the exceptions.
shell_impls = {'mod.rs', 'command/route.rs', 'command/events.rs', 'command/pump.rs', 'dev/capture_scenario.rs', 'dev/home_lab.rs', 'dev/screen_lab.rs', 'dev/settings_lab.rs'}
for path in (root / 'src/app').rglob('*.rs'):
    relative = path.relative_to(root / 'src/app').as_posix()
    if relative not in shell_impls and not fixture(path) and re.search(r'^impl\s+Shell\b', path.read_text(encoding="utf-8"), re.M):
        errors.append(f'src/app/{relative}: `impl Shell` outside the composition root; give the part its own entity')
if (lines := len((root / 'src/app/mod.rs').read_text(encoding="utf-8").splitlines())) > 800:
    errors.append(f'src/app/mod.rs: {lines} lines; the composition root holds at most 800')
# The window's composition and views pass Rust values, never untyped JSON
# (`serde_json::Value`, `json!`): JSON stays at the wire edges (the Agent
# contract and providers, Cloud API clients, disk stores, bundled data).
# A feature's saved-state codec, its infrastructure adapters and dev
# fixtures are such edges.
untyped_json = re.compile(r'\bValue\b|json!|serde_json::(?:to_value|from_value|Map)')
def json_edge(path):
    return fixture(path) or 'dev' in path.parts or 'infrastructure' in path.parts \
        or path.name in ('infrastructure.rs', 'persistence.rs')
views = [*(root / 'src/app').rglob('*.rs'), *(root / 'src/ui').rglob('*.rs'),
         *(root / 'src/features/agent_bench').rglob('*.rs'),
         *(p for p in (root / 'src/features').rglob('*.rs') if 'ui' in p.parts or p.name == 'ui.rs')]
for path in sorted(set(views)):
    if not json_edge(path) and untyped_json.search(rust_paths.strip(path.read_text(encoding="utf-8"))):
        errors.append(f'{path.relative_to(root)}: composition or view code handles untyped JSON')
for path in (root / 'src/agent/model_connections').rglob('*.rs'):
    if re.search(r'\b(?:gpui|wry)\s*::|crate::features', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: model configuration depends on presentation')
for path in [root / 'src/features/model_connections/ui.rs']:
    if re.search(r'\b(?:security_framework|reqwest)\s*::|\bstd\s*::\s*(?:fs|process|thread|net)|configuration::', path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: model configuration view bypasses native client')
# Product-level owners must survive the language port; views do not persist data.
for relative in ['src/file_bench/document_session/document_editing_session.rs','src/file_bench/document_session/types.rs','src/features/settings/preference_types.rs','src/features/settings/sidebar/settings_sidebar_model.rs','src/features/create_new/create_entry_menu_registry.rs','src/features/create_new/create_entry_draft.rs','src/typography/mod.rs']:
    path=root / relative
    if re.search(r'\b(?:gpui|gpui_kit|cap_std)\s*::|\bstd\s*::\s*(?:fs|process|thread)',path.read_text(encoding="utf-8")):
        errors.append(f'{relative}: pure product model owns presentation or I/O')
for path in list((root/'src/features/settings/main').glob('*.rs'))+[root/'src/features/settings/settings_workspace_surface.rs',root/'src/features/create_new/create_entry_dialog.rs']:
    if re.search(r'crate::platform|\bstd\s*::\s*(?:fs|process|thread)',path.read_text(encoding="utf-8")):
        errors.append(f'{path.relative_to(root)}: view bypasses its controller/native port')
# Component library: product screens compose `ui::components`. GPUI Kit's
# styled components (its default look) and per-view palettes stay out of
# feature and app code; Kit's headless `gpui_kit::base` layer is fine.
stock = re.compile(r"\bgpui_kit\s*::\s*component\s*::\s*(?:button|menu|switch|checkbox|tab|select|dropdown|popover|dialog|radio|toggle)\b|\b(?:PopupMenu|PopupMenuItem|ContextMenuExt|DropdownMenu|ButtonVariants|ButtonCustomVariant)\b")
palette = re.compile(r"\bTheme\s*::\s*new\s*\(")
for folder in ["src/features", "src/app"]:
    for path in (root / folder).rglob("*.rs"):
        source = path.read_text(encoding="utf-8")
        if stock.search(source):
            errors.append(f"{path.relative_to(root)}: GPUI Kit stock component; use ui::components")
        if palette.search(source):
            errors.append(f"{path.relative_to(root)}: builds its own palette; read cx.palette()")
for retired in ["src/ui/primitives.rs", "src/ui/menu.rs", "src/ui/exact_text.rs",
                "src/features/settings/components.rs", "src/geometry/menu_position.rs"]:
    if (root / retired).exists():
        errors.append(f"{retired}: retired presentation helper remains; use ui::components")
# Framed surfaces: `ui::components` submodules stay private so internal
# helpers (`padding_box_fill`, `child_id`) cannot leak, and menu/dialog
# outer-radius tokens (`MENU_RADIUS`, `DIALOG_RADIUS`) are resolved by
# `SurfaceFrame` / `Menu` / `Dialog` rather than hand-rolled `div` shells.
components_mod = code(root / "src/ui/components/mod.rs")
for found in re.finditer(r"\bpub\s+mod\s+(\w+)\s*;", components_mod):
    errors.append(
        f"src/ui/components/mod.rs: `pub mod {found.group(1)}` exposes component internals; re-export public types"
    )
surface_token = re.compile(r"\b(?:MENU_RADIUS|DIALOG_RADIUS)\b")
for path in (root / "src").rglob("*.rs"):
    if path == root / "src/theme.rs" or root / "src/ui/components" in path.parents:
        continue
    if surface_token.search(code(path)):
        errors.append(
            f"{path.relative_to(root)}: hand-rolled menu/dialog surface radius; compose ui::components::{{Menu, Dialog, SurfaceFrame}}"
        )
# Surfaces the product retired (qubits `6f896add1`, `acf8b23df`): the Cloud
# services dialog and its pages, Share with people, Project Reach and the
# missing-project replacement. They stay retired.
for retired in ["src/features/cloud/services", "src/app/share_panel.rs",
                "src/workspace/cloud/share.rs", "src/workspace/cloud/access_points.rs",
                "src/workspace/cloud/permissions.rs"]:
    if (root / retired).exists():
        errors.append(f"{retired}: retired Cloud surface returned")
for path in (root / 'src').rglob('*.rs'):
    source = path.read_text(encoding="utf-8")
    for token in ("share_onboarding", "ReplaceCloud", "CloudServices", "cloud_header("):
        if token in source:
            errors.append(f"{path.relative_to(root)}: names the retired {token}")
# Surfaces v0.4.4 retired: the place menu's audience and link rows, the
# Homepage's audience groups and team selector, and the personal/team space
# kinds. The place menu navigates; places group the Homepage.
for path in (root / 'src').rglob('*.rs'):
    source = path.read_text(encoding="utf-8")
    for token in ("PersonalShared", "TeamShared", "local_audience(", "devices_audience(",
                  "HomeMenu::Team", "AudienceAction::Disconnect", "AudienceAction::Send",
                  "SpaceKind"):
        if token in source:
            errors.append(f"{path.relative_to(root)}: names the retired {token} (v0.4.4)")
# Style system: `theme.rs` is the only colour source (the active theme as
# po-theme resolved it) and `file_bench/tokens.rs` the document viewers';
# Native colours and document defaults are defined by the Rust theme crate.
colour_literal = re.compile(r"\b(?:rgb|rgba|hsla|hsl)\s*\(|\b(?:Rgba|Hsla)\s*\{\s*[rh]\s*:|\"#[0-9a-fA-F]{6}(?:[0-9a-fA-F]{2})?\"")
colour_sources = {root / 'src/theme.rs', root / 'src/file_bench/tokens.rs'}
for path in (root / 'src').rglob('*.rs'):
    if (path in colour_sources or root / 'src/platform/themes' in path.parents
            or root / 'src/themes' in path.parents
            or path.name == 'tests.rs' or path.name.endswith('_tests.rs')
            or 'tests' in path.relative_to(root / 'src').parts):
        continue
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if colour_literal.search(line) and not line.lstrip().startswith('//'):
            errors.append(f'{path.relative_to(root)}:{number}: colour literal outside theme.rs')
# Rust is the single authoring surface. JSON is only generated package data.
for folder in ['assets/themes','core/theme/src/themes/builtin','desktop/ui-templates/examples']:
    for path in sorted((real_root / folder).rglob('*')):
        if path.is_file() and path.suffix in {'.css', '.json'}:
            errors.append(f'{path.relative_to(real_root).as_posix()}: native style sources must use Rust')

for path in sorted((real_root / 'desktop').rglob('*.rs')):
    relative = path.relative_to(real_root)
    if path.name == 'tests.rs' or path.name.endswith('_tests.rs') or 'tests' in relative.parts:
        continue
    lines = path.read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        # An inline test module ends the file's own code.
        if line.strip() == '#[cfg(test)]':
            following = [l.strip() for l in lines[number:] if l.strip() and not l.strip().startswith('#[')]
            if following and re.match(r'(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{', following[0]):
                break
        if '"--po-' in line and not line.lstrip().startswith('//'):
            errors.append(f'{relative.as_posix()}:{number}: a "--po-*" name; read the typed theme field')
# Frontend state hygiene guardrails (GPUI best practices):
# 1. Pure visual hover must use GPUI `group` + `group_hover`, never entity `.on_hover()`.
#    Non-visual `.on_hover()` (timers, keyboard/pointer index sync, physics tilt, drag leave,
#    cross-cell table handles) must either live in the audited semantic list below or carry a
#    `// hover-state:` justification within the preceding 3 lines.
SEMANTIC_ON_HOVER_ALLOWLIST = {
    'src/ui/components/notice.rs',
    'src/ui/components/menu.rs',
    'src/app/home/projects/groups_view.rs',
    'src/app/home/projects/machine_views.rs',
    'src/app/home/projects/row.rs',
    'src/app/home/value/mod.rs',
    'src/app/home/components/layout.rs',
    'src/app/window_cloud/sign_in/mod.rs',
    'src/app/window_cloud.rs',
    'src/app/cloud_computer_ui.rs',
    'src/app/right_sidebar/files_browser/views.rs',
    'src/features/terminal/view/mod.rs',
    'src/file_bench/host/mod.rs',
    'src/file_bench/engines/table/controls.rs',
    'src/file_bench/engines/view/mod.rs',
    'src/file_bench/viewers/markdown/features/table/controls.rs',
    'src/file_bench/viewers/csv/view/expand.rs',
    'src/file_bench/viewers/csv/view.rs',
}
for path in (root / 'src').rglob('*.rs'):
    if fixture(path):
        continue
    rel = path.relative_to(root).as_posix()
    lines = path.read_text(encoding="utf-8").split('#[cfg(test)]')[0].splitlines()
    for idx, line in enumerate(lines):
        if '.on_hover(' in line and not line.lstrip().startswith('//'):
            window = "\n".join(lines[max(0, idx - 3):idx + 1])
            if rel not in SEMANTIC_ON_HOVER_ALLOWLIST and 'hover-state:' not in window:
                errors.append(
                    f'{rel}:{idx + 1}: unannotated .on_hover() — prefer GPUI group_hover '
                    'for pure-visual hover or add a `// hover-state: <reason>` comment'
                )
        if rel.startswith('src/app/right_sidebar/') and re.match(
            r'^\s{4}(?:pub(?:\([^)]*\))?\s+)?hosted_project\s*:\s*Option<String>\s*,',
            line,
        ):
            errors.append(
                f'{rel}:{idx + 1}: mirrored hosted_project field in right_sidebar — '
                'read the shared ActiveDrawerHost entity instead'
            )
        if rel.startswith('src/app/') and 'Rc<Cell<(bool,' in line:
            errors.append(
                f'{rel}:{idx + 1}: anonymous boolean-tuple Rc<Cell<...>> — '
                'use a named state struct (e.g. TopChromeState)'
            )
        if (
            rel.startswith('src/app/right_sidebar/')
            and not line.lstrip().startswith('//')
            and (
                re.search(r'\.(?:text_size|line_height)\s*\(\s*px\s*\(\s*\d', line)
                or re.search(r'\.text_(?:xs|sm|base|lg|xl|2xl|3xl)\s*\(\s*\)', line)
            )
        ):
            errors.append(
                f'{rel}:{idx + 1}: hardcoded typography literal in right_sidebar — '
                'use theme::ty() roles instead'
            )
        if (
            (
                rel.startswith('src/file_bench/viewers/markdown/')
                or rel.startswith('src/features/chat_session/')
            )
            and not line.lstrip().startswith('//')
            and '.overflow_x_scroll()' in line
            and '.restrict_scroll_to_axis()' not in line
        ):
            next_window = "\n".join(lines[idx:min(len(lines), idx + 3)])
            if '.restrict_scroll_to_axis()' not in next_window:
                errors.append(
                    f'{rel}:{idx + 1}: bare .overflow_x_scroll() inside vertical document/transcript — '
                    'use ui::scroll_axis::HorizontalScrollState + horizontal_wheel_overlay '
                    '(or .restrict_scroll_to_axis()) so vertical wheel never drifts wide blocks sideways'
                )
# Crates: every source file belongs to the one crate whose src/ holds it
# (core/*/src, desktop/*/src). Its crate root (src/lib.rs, or src/main.rs for
# the app) declares each top-level module there, and an inline module
# (`pub mod workspace { pub mod contracts; }`) each file of a folder another
# crate continues; an undeclared file is silently never compiled. Crate roots
# mount nothing from another crate, except the app's frame benchmarks, which
# build po-file-bench's `bench.rs` helpers too.
MOD_ITEM = r'^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*'


def braced(text, start):
    """The end of the `{ … }` block whose `{` is just before `start`."""
    depth = 1
    while depth:
        depth += {'{': 1, '}': -1}.get(text[start], 0)
        start += 1
    return start


def outer(text):
    """`text` without what any `{ … }` block holds: its own declarations."""
    out, i = [], 0
    while (j := text.find('{', i)) >= 0:
        out.append(text[i:j + 1])
        i = braced(text, j + 1) - 1
    return ''.join(out) + text[i:]


def inline_modules(text, folder=Path()):
    """(folder, body) of every inline `mod name { … }`, nested ones included."""
    i = 0
    while (m := re.compile(MOD_ITEM + r'\{', re.M).search(text, i)):
        end = braced(text, m.end())
        body = text[m.end():end - 1]
        yield folder / m.group(1), body
        yield from inline_modules(body, folder / m.group(1))
        i = end


def declared_in(text):
    return set(re.findall(MOD_ITEM + r'[;{]', outer(text), re.M))


for crate in source_view.crate_dirs(real_root):
    src = crate / 'src'
    crate_root = src / 'main.rs' if (src / 'main.rs').is_file() else src / 'lib.rs'
    # A desktop crate may expose both a binary and a library. Inspect the
    # declarations and external mounts in both standard Cargo roots.
    roots = [src / file for file in ('main.rs', 'lib.rs') if (src / file).is_file()]
    text = re.sub(r'//[^\n]*', '', '\n'.join(path.read_text(encoding="utf-8") for path in roots))
    declared = declared_in(text)
    for entry in sorted(src.iterdir()):
        name = entry.stem if entry.suffix == '.rs' else entry.name
        if entry not in roots and (entry.suffix == '.rs' or entry.is_dir()) and name not in declared:
            errors.append(f'{entry.relative_to(real_root)}: declared by no crate root')
    for folder, body in inline_modules(text):
        if not (src / folder).is_dir():
            continue  # an inline module of code (tests), not a folder
        children = declared_in(body)
        for entry in sorted((src / folder).iterdir()):
            if (entry.suffix == '.rs' or entry.is_dir()) and (entry.stem if entry.suffix == '.rs' else entry.name) not in children:
                errors.append(f'{entry.relative_to(real_root)}: not declared by {crate_root.relative_to(real_root)}')
    for target in re.findall(r'#\[path\s*=\s*"([^"]*)"\]', text):
        # External test modules must be gated and belong to this crate.
        package = source_view.crate_name(crate).replace('-', '_')
        if (re.fullmatch(r'\.\./\.\./\.\./tests/(regression|performance)/[\w-]+/[a-z]+/'
                         + re.escape(package) + r'/[\w./-]+\.rs', target)
                and (src / target).resolve().is_relative_to(real_root / 'tests')
                and re.search(r'#\[cfg\(test\)\]\s*#\[path\s*=\s*"' + re.escape(target) + r'"\]', text)):
            continue
        if target.startswith('..') and not target.endswith('file-bench/src/bench.rs'):
            errors.append(f'{crate_root.relative_to(real_root)}: mounts {target} from another crate')
# Unified Chat Session anti-regression guard: retired duplicate Chat UI,
# legacy desktop_agent/ui/, and local-coupled compute.rs must never return.
retired_chat_files = [
    'src/features/cloud/agent/conversation.rs',
    'src/features/cloud/agent/item.rs',
    'src/features/cloud/agent/attachments.rs',
    'src/features/desktop_agent/ui',
    'src/features/desktop_agent/ui/panel/mod.rs',
    'src/features/desktop_agent/ui/panel/launcher.rs',
    'src/features/desktop_agent/infrastructure/compute.rs',
    'src/features/desktop_agent/workbench/item.rs',
]
for rel in retired_chat_files:
    if (root / rel).exists():
        errors.append(f'{rel}: retired duplicate chat UI or local-coupled compute module; use features/chat_session')
retired_chat_symbols = re.compile(r'\b(?:CloudAgentConversation|CloudAgentItem|AgentChatTabPanel|AgentChatItem)\b')
for path in (root / 'src').rglob('*.rs'):
    if retired_chat_symbols.search(code(path)):
        errors.append(f'{path.relative_to(root)}: references retired duplicate chat UI type; use UnifiedChatConversation / UnifiedChatItem')

# Rendering stays cheap (puppy-docs threads-and-scheduling: foreground never
# blocks, idle never redraws).
# - Pictures are made by their owners only. GPUI keeps a painted RenderImage in
#   the atlas until `drop_image`, and `img(Arc<Image>)` / `img(path)` keep the
#   decoded picture in the app's asset cache for its lifetime. Everything else
#   asks the picture store (`ui::media::pictures`), which decodes off the
#   foreground thread, bounds what it keeps and releases what it lets go of.
picture_owners = (
    'src/ui/media/',                                   # the store and its helpers
    'src/features/cloud/screen/video/',                # streamed frames (MediaPlayback)
    'src/file_bench/viewers/',                         # viewers own their pages and frames
    'src/render_service/',                             # diagram and HTML snapshots
    'src/file_bench/workbench/pane_preview.rs',        # one drag preview, dropped with it
)
# Clipboard images are written, never painted.
clipboard_images = ('src/app/file_mode.rs', 'src/features/cloud/screen/session.rs')
making_a_picture = re.compile(r'\bRenderImage::new\(|\bImage::from_bytes\(|\.to_image_data\(|ImageSource::from\(\s*(?:std::path::)?PathBuf')
for path in (root / 'src').rglob('*.rs'):
    rel = path.relative_to(root).as_posix()
    if fixture(path) or path.name.endswith('_tests.rs') or rel.startswith(picture_owners) or rel in clipboard_images:
        continue
    if making_a_picture.search(code(path)):
        errors.append(f'{path.relative_to(root)}: makes a picture outside its owner; ask ui::media::pictures')
# - Repeating motion goes through `ui::motion::Loop`: a repeating GPUI
#   animation redraws its whole view on every display frame for as long as it
#   is laid out, seen or not.
repeating = re.compile(r'Animation::new\((?:[^()]|\([^()]*\))*\)\s*(?:\.\w+\([^()]*\)\s*)*\.repeat\(\)', re.S)
for path in (root / 'src').rglob('*.rs'):
    if fixture(path) or path.name.endswith('_tests.rs') or path.relative_to(root).as_posix().startswith('src/ui/motion'):
        continue
    if repeating.search(code(path)):
        errors.append(f'{path.relative_to(root)}: repeating animation redraws every frame; use ui::motion::Loop')

# Views stay readable: a view file over 500 lines (its tests aside) is
# reported, not refused; split it along the product's components.
large_views = []
view_roots = [*(root / 'src/features').glob('*/ui'), root / 'src/features/agent_bench',
              root / 'src/features/chat_session', root / 'src/app/right_sidebar']
view_files = sorted({path for base in view_roots for path in base.rglob('*.rs')})
for path in view_files:
    if fixture(path):
        continue
    lines = len(path.read_text(encoding="utf-8").split('#[cfg(test)]')[0].splitlines())
    if lines > 500:
        large_views.append(f'{path.relative_to(root)} ({lines})')
if large_views:
    print(source_view.physical('Views over 500 lines: ' + ', '.join(sorted(large_views)), real_root))
import subprocess  # noqa: E402
editor_arch = subprocess.run(
    [sys.executable, '-B', str(Path(__file__).resolve().parent / 'check-editor-architecture.py')],
    cwd=real_root,
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
)
if editor_arch.returncode:
    errors.append(editor_arch.stdout.rstrip())
else:
    print(source_view.physical(editor_arch.stdout.rstrip(), real_root))
editor_self_test = subprocess.run(
    [sys.executable, '-B', str(Path(__file__).resolve().parent / 'check-editor-architecture.py'), '--self-test'],
    cwd=real_root,
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
)
if editor_self_test.returncode:
    errors.append(editor_self_test.stdout.rstrip())
platform_arch = subprocess.run(
    [sys.executable, '-B', str(Path(__file__).resolve().parent / 'check-platform-boundaries.py')],
    cwd=real_root,
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
)
if platform_arch.returncode:
    errors.append(platform_arch.stdout.rstrip())
else:
    print(source_view.physical(platform_arch.stdout.rstrip(), real_root))
platform_self_test = subprocess.run(
    [sys.executable, '-B', str(Path(__file__).resolve().parent / 'check-platform-boundaries.py'), '--self-test'],
    cwd=real_root,
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
)
if platform_self_test.returncode:
    errors.append(platform_self_test.stdout.rstrip())

# ADE View quiet inks. Text and icons at rest take the ink ladder
# (`Theme::ink_secondary / ink_tertiary / ink_faint`, `AgentTheme::text_meta /
# text_faint`). A private `alpha(t.subtle, 0.8)` or `mix(subtle, canvas, 0.7)`
# puts another grey a hair away from a real one, which reads as dirt. The
# theme files that define the ladder are exempt.
quiet_ink_mix = re.compile(r"\b(?:alpha|mix)\(\s*[\w.()]*\b(?:subtle|text_subtle)\b\s*,")
ade_ink_roots = [
    root / "src/features/chat_session",
    root / "src/app/agent_sidebar",
    root / "src/app/agent_bench",
    root / "src/features/agent_bench",
    root / "src/ui/components/sidebar.rs",
]
ade_ink_exempt = {root / "src/features/chat_session/ui/theme.rs"}
for ade_root in ade_ink_roots:
    paths = [ade_root] if ade_root.suffix == ".rs" else sorted(ade_root.rglob("*.rs"))
    for path in paths:
        if path in ade_ink_exempt or "tests" in path.parts or path.name.endswith("tests.rs"):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if quiet_ink_mix.search(line):
                errors.append(
                    f"{path.relative_to(root)}:{number}: private quiet grey; use the ink ladder (Theme::ink_*)"
                )

# Violations recorded in tools/ui-boundary-baseline.json (per file and rule,
# with a count) pass; anything new, or more of the same in a file, fails.
# Shrink it as code is fixed: `python3 tools/check-ui-boundaries.py --update-baseline`.
# Multi-line results from the editor/platform guards keep their own baselines.
import collections  # noqa: E402
import json  # noqa: E402
baseline_path = real_root / 'tools/ui-boundary-baseline.json'


def baseline_key(error):
    # Windows prints `src\ui\x.rs`; the baseline is written with `/`.
    path, sep, rest = error.partition(':')
    return re.sub(r'^([^\s:]+):\d+:', r'\1:', path.replace('\\', '/') + sep + rest)


counts = collections.Counter(baseline_key(e) for e in errors if '\n' not in e)
if '--update-baseline' in sys.argv:
    baseline_path.write_text(json.dumps({
        'description': 'Existing UI boundary violations, per file and rule, that the guard lets pass. '
                       'Only shrink it: fix code, then rerun with --update-baseline.',
        'violations': dict(sorted(counts.items())),
    }, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')
    print(f'Wrote {sum(counts.values())} baseline exemption(s) to tools/ui-boundary-baseline.json.')
    raise SystemExit(0)
allowed = json.loads(baseline_path.read_text(encoding='utf-8'))['violations'] if baseline_path.exists() else {}
errors = [e for e in errors if '\n' in e or counts[baseline_key(e)] > allowed.get(baseline_key(e), 0)]
if errors:
    raise SystemExit(source_view.physical("\n".join(errors), real_root))
fixed = sum(max(0, n - counts.get(k, 0)) for k, n in allowed.items())
if fixed:
    print(f'{fixed} baseline exemption(s) are fixed; shrink tools/ui-boundary-baseline.json with --update-baseline.')
print("Native UI boundary guard passed (GPUI primitives, Markdown layers and retired framework guard)")
