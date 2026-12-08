# `features/chat_session` — Single Source of Truth for Chat Session UI & Pure Presentation Domain

Every chat conversation surface in PuppyOne (**this computer**, **another computer** over SSH,
**Cloud Hosted** and **Cloud Personal BYO** — each through its adapter in `features/session_ports` —
**IDE / HTML File Mode**, and the **New Chat Launcher** in `app/agent_bench`) renders through this
**single unified presentation layer** and drives its conversation through **one session client**:
- **ONE conversation view**: `UnifiedChatConversation`
- **ONE workbench tab**: `UnifiedChatItem`
- **ONE reusable GPUI primitive library**: `features/chat_session/ui/`
- **ONE GPUI-free presentation domain**: `features/chat_session/domain/`
- **ONE Provider-scoped billing / compute dock**: `features/chat_session/compute_dock.rs`

---

## 1. Two Strictly Orthogonal Axes: Execution Host × Agent Provider (Billing)

PuppyOne separates **where an Agent runs** from **which Agent Provider runs (and whether it is billed)**:

```text
Execution Host (Where)            Agent Provider (Who & Billing Mode)
──────────────────────            ──────────────────────────────────────────────────────────
1. Local (This Mac / PC)    ───┐  ┌── PuppyOne Built-in Agent (`puppyone-agent` / `cloud-pi`)
2. Remote Host (`russh`)    ───┼──┤     ProviderBillingMode::ManagedBilled
3. Cloud (Sandbox / VM)     ───┘  │     · Billed via PuppyOne Wallet / ManagedCompute on
                                  │       EVERY host (Local, Remote, AND Cloud)
                                  │     · Declares Capability::ModelConnections → mounts
                                  │       compute_dock.rs automatically
                                  │
                                  └── 3rd-Party CLI / ACP Providers
                                        (`codex`, `claude`, `opencode`, `pi`,
                                         `cursor`, `hermes`, `workbuddy`)
                                        ProviderBillingMode::BringOwn
                                        · Unbilled by PuppyOne on EVERY host
                                          (Local, Remote, AND Cloud Personal BYO)
                                        · Uses the user's own CLI login / API key
```

**Core Invariant**: Billing follows the **Agent Provider** (`po-contracts::agent::contract::provider_catalog::ProviderBillingMode` + `ProviderCapability::billing`), **never** Local vs. Cloud.

| Execution Host | PuppyOne Built-in (`puppyone-agent` / `cloud-pi`) | 3rd-Party CLI (`codex`, `claude`, `opencode`, `pi`, `cursor`, `hermes`, `workbuddy`) |
| --- | --- | --- |
| **Local (`This Mac`)** | `ManagedBilled` — `compute_dock.rs` active (Wallet / ManagedCompute or user custom ModelConnections) | `BringOwn` — Unbilled; user's local CLI login |
| **Remote Host (`russh`)** | `ManagedBilled` — Host-side `puppyone-agent` billed identically via `ProviderCapability` | `BringOwn` — Unbilled; remote machine's CLI login |
| **Cloud (`Sandbox / VM`)** | `ManagedBilled` — Hosted `cloud-pi` sandbox billed via PuppyOne Cloud account | `BringOwn` — Unbilled Cloud Personal BYO (`CloudByoSessionPort`); user's own CLI login |

Single canonical provider registry: `po-contracts::agent::contract::provider_catalog` (`CANONICAL_PROVIDERS`, `ProviderBillingMode`, `lookup_provider`, `provider_billing_mode`, `canonical_icon_key`, `canonical_display_name`).

---

## 2. One Path for Every Chat: Ports and Adapters

Every chat, whichever machine runs it, goes **UI → session client → `AgentSessionPort` → one adapter per kind of machine**. The UI and the session client never ask which machine they talk to; what a machine can and cannot do is declared in `MachineCapabilities` and the UI renders by that declaration.

```text
================================================================================
Layer 1: Window Perspectives & Composition Root (src/app/)
  IdeShell / AdeShell / FileMode / RightSidebar / ActiveContext / MachinePool
================================================================================
                                      │ mounts Workbench tabs & New Thread Launcher
                                      ▼
================================================================================
Layer 2: Contribution-Neutral Workbench & Launcher
  src/features/agent_bench/  (zero imports of desktop_agent or cloud)
  src/app/agent_bench/       (L1 New Thread Launcher, History, Attachments)
================================================================================
                                      │ composes UnifiedChatItem / HistoryBrowser / Pickers
                                      ▼
================================================================================
Layer 3: The chat (src/features/chat_session/)
  ├── conversation/        UnifiedChatConversation: one view for every chat
  │   └── engine/          the chat for sessions whose machine reports its whole
  │                        state (runtime readiness, routing, prepared session,
  │                        staged references, recovery cards) — data-driven by
  │                        `reports_session_state`, never "if local"
  ├── session/             THE session client: UnifiedSessionController
  │                        client.rs   follow events by sequence, fold them into
  │                                    the display, drafts, session commands
  │                        turn.rs     send (request id; a lost receipt is looked
  │                                    up before sending again), stop, approvals,
  │                                    questions, retry, take over
  │                        references.rs  the draft's files, images, workspace
  │                                    entries (kept here, or staged by the
  │                                    machine when it declares `staging`)
  │                        history.rs  what every History shares + PortHistory
  │                        state.rs    UnifiedSessionState
  ├── presentation.rs / compute_dock.rs / domain/ / ui/ / item.rs
================================================================================
                                      │ only Arc<dyn AgentSessionPort>
                                      ▼
================================================================================
Layer 4: The interface (src/agent/contract/session_port/, crate po-contracts)
  AgentSessionPort · MachineCapabilities · RunEvent · SessionCommand ·
  SessionBackendSnapshot (+ the whole session state for engines that report it)
  conformance.rs — ONE behaviour suite every adapter must pass
================================================================================
                                      │ one adapter per kind of machine
                                      ▼
================================================================================
Layer 5: Adapters (src/features/session_ports/) — the way there and back only
  local/         this computer: the in-process po-agent engine (engine/: the
                 engine controller, submission, references, its History);
                 calls on the window thread go straight in, others queue for
                 it; runs.rs reads each turn from the engine's display as
                 RunEvents
  remote_host/   another computer over SSH, over the Channel 1 wire client
                 that stays with the SSH link (workspace/hosts/agent_session),
                 as the Cloud's HTTP client stays in workspace/cloud
  cloud_hosted/  PuppyOne Cloud's hosted Agent (`cloud-pi`): Hub, controller,
                 transcript cache, the Cloud's History, Cloud runs as the
                 shared display
  cloud_byo/     a personal cloud computer running the user's own CLI Agent,
                 with its BYO session store
  memory.rs      in-memory reference adapter for tests
================================================================================
                                      │
                                      ▼
================================================================================
Layer 6: Engines and machines
  po-agent on this computer (desktop_agent/workbench: this computer's chat tabs)
  po-agent on another computer (features/hosts/agent_executor.rs, served over SSH)
  PuppyOne Cloud control plane + sandboxes, personal BYO VMs
================================================================================
```

Machine-specific features stay machine-specific without leaking into the UI:
- **Capabilities** say what a machine offers (`attachments.staging`, `reports_session_state`, `supports_steer`, `close_policy`, …).
- **`SessionCommand`s** carry session-level work outside a run (discover runtimes, prepare a session, stage references, retry the display, start a model connection); a machine that offers none answers `Unsupported`.
- **`SessionBackendSnapshot::engine`** carries the whole session state for engines that report it; the chat renders it through the same view model as every other session.

- **One event vocabulary**: every adapter reports a turn as `RunEvent`s followed by sequence. Machines that report whole snapshots (the Cloud's runs, a personal Agent's transcript) turn each change into a `Reset` / `Terminal` event through `SnapshotRunFeed`; this computer's adapter reads each turn from the engine's display with `IncrementalRunProjector`.
- **One behaviour suite**: `session_port::conformance` runs against all five adapters (local, remote host over a real `russh` loopback, Cloud hosted, Cloud BYO, memory): stable capabilities, idempotent submit by request id, receipts, events by sequence that fold into the run, Stop, history through `list_sessions` / `get_runs`.
- **History through the interface**: each machine keeps its conversations where it likes — this computer in its runtimes' own stores (`local/engine/conversation_history_controller.rs`), the Cloud in its hosted catalog plus the BYO session files (`cloud_hosted/history.rs`), another computer behind its port (`PortHistory`). All of them build their rows and state with `session/history.rs`.
- There is **one path**: no legacy arm, no environment switch.

---

## 3. High-FPS Scroll & Multi-Tier Caching Pipeline (Inside `ui/transcript/` & `ui/markdown/`)

```text
UnifiedChatConversation
  └── ChatSessionShell (conversation/shell.rs)
        ├── TaskBar + StatusCard stack + DiagnosticsBlock
        ├── TranscriptView (ui/transcript/view.rs — lightweight relative stage)
        │     ├── [1] TranscriptListView.cached(fill())  ◀── Retained Prepaint/Paint!
        │     │        • Owns list() inside DocumentSelectionHost
        │     │        • Renders rows from non-entity Rc<RefCell<TranscriptModel>>
        │     │        • NEVER reads scroll offset in render(); NEVER mutates on scroll
        │     │        • Composer typing, dock updates & 900ms scrollbar fades hit cache
        │     │          → 0 render_row calls, 0 layout, 0 paint!
        │     └── [2] JumpLatestOverlay (independent uncached sibling Entity)
        │              • Hosts TopFade, VerticalScrollbar (120fps fade) & Jump-to-latest
        └── Bottom Dock (ComposerView / ReadOnlyTaskDock / ComputeDock / Recovery)
                                      │
                                      ▼
ui/markdown/ (cache.rs, blocks.rs, table.rs, code.rs, highlight.rs)
  • L1 AST Cache (512 LRU)            ──► Arc<Vec<Block>>
  • L2 PreparedInline Cache (1024)    ──► Arc<PreparedInline>
  • L2 TableColumnMetrics Cache (256) ──► Arc<[f32]> (0 repeat shape_line)
  • L2 PreparedCode Cache (256)       ──► Arc<PreparedCode>
                                      │
                                      ▼
src/ui/rich_text/ (L3 TextLayout Cache — 1024 LRU via StyledText::with_layout)
```

---

## 4. Directory Hierarchy

```text
src/
├── agent/contract/session_port/          ← the interface (po-contracts)
│   ├── port.rs                           ← AgentSessionPort, SessionBackendSnapshot, DraftOverride
│   ├── types.rs                          ← SubmitTurn, RunEvent, SessionControlAction, SessionCommand
│   ├── session_state.rs                  ← AgentControllerState: a session's whole state
│   ├── capabilities.rs                   ← MachineCapabilities
│   └── conformance.rs                    ← the suite every adapter passes
│
└── features/
    ├── chat_session/                     ← the chat
    │   ├── session/                      ← the one session client
    │   │   ├── client.rs / turn.rs / references.rs / history.rs / state.rs
    │   ├── conversation/                 ← UnifiedChatConversation + shell + status + task_bar …
    │   │   └── engine/                   ← sessions that report their whole state
    │   │       ├── routing.rs / seeded.rs / status.rs
    │   ├── presentation.rs / compute_dock.rs / item.rs / fixture.rs
    │   ├── domain/                       ← pure Rust (ZERO gpui)
    │   ├── ui/                           ← reusable GPUI chat primitives
    │   └── tests/
    │
    ├── session_ports/                    ← one adapter per kind of machine (private modules,
    │   ├── local/                        ←   items exported from mod.rs)
    │   │   ├── port.rs / runs.rs / snapshot.rs / capabilities.rs
    │   │   ├── engine/                   ← the engine controller, submission, references, History
    │   │   ├── domain/ / infrastructure/host/
    │   ├── remote_host/                  ← port.rs, lazy.rs (names the computer when PuppyOne
    │   │                                    is not open there)
    │   ├── cloud_hosted/                 ← Hub, controller, port, History, transcript cache, projection
    │   ├── cloud_byo/                    ← port, BYO session store
    │   └── memory.rs
    │
    ├── desktop_agent/workbench/          ← this computer's chat tabs (AgentChats)
    ├── cloud/agent/                      ← Cloud only: hosted chats pool, picker
    └── hosts/agent_executor.rs           ← another computer's side: runs the turns it is sent

src/workspace/hosts/agent_session/        ← the SSH link's Channel 1: wire protocol, the access
                                             side's client, the host side's server
                                             (test_harness.rs: a russh loopback for tests)
```

---

## 5. CI-Enforced Architectural Invariants (`tools/check-ui-boundaries.py`)

1. **Single Chat UI & Zero Duplicate Stacks**:
   - `features/desktop_agent/ui/` **MUST NOT EXIST** (permanently retired; all shared chat UI lives in `features/chat_session/ui/`).
   - `features/desktop_agent/infrastructure/compute.rs` **MUST NOT EXIST** (Provider-scoped compute snapshot & dock live in `features/chat_session/compute_dock.rs`).
   - Retired files (`features/cloud/agent/{conversation.rs, item.rs, attachments.rs}`, `features/desktop_agent/ui/panel/{mod.rs, launcher.rs}`, `features/desktop_agent/workbench/item.rs`) and retired symbols (`CloudAgentConversation`, `CloudAgentItem`, `AgentChatTabPanel`, `AgentChatItem`) are blocked by CI.
2. **Strict Unidirectional Dependency Graph**:
   - `features/cloud/` **MUST NEVER** import `features::desktop_agent` (use `features::chat_session`).
   - `features/chat_session/ui/` and `features/desktop_agent/` **MUST NEVER** import `features::cloud` or `workspace::cloud::agent`.
   - `features/chat_session/ui/` sees `agent::contract` only and never handles wire JSON outside tests/fixtures.
   - `features/chat_session/domain/` is 100% pure Rust (zero `gpui::`, zero OS I/O, zero concrete provider names).
   - The chat reaches machines only through `AgentSessionPort`; every adapter lives in `features/session_ports/` and passes `agent::contract::session_port::conformance`.
   - Every cross-feature import goes through `features/<name>/mod.rs` (no `deep_feature_imports`).
3. **Provider-Scoped Billing & Capability-Driven UI**:
   - Billing/compute availability derives from `ProviderCapability::billing` (`ProviderBillingMode::ManagedBilled` vs `BringOwn`) and `Capability::ModelConnections`, never from `Local` vs `Cloud`.
4. **High-FPS Transcript & Quiet Scroll Host**:
   - `TranscriptListView` stays isolated behind `.cached(fill())` while `JumpLatestOverlay` remains an uncached sibling. Never mutate entities or read scroll offsets inside `render()` / `prepaint()` / `render_item`.
