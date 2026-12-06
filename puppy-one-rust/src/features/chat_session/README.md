# `features/chat_session` — Single Source of Truth for Chat Session UI

Every chat conversation surface in PuppyOne (**Local Agent** via `features/desktop_agent`,
**Remote Host Agent** via `workspace/hosts::agent_session`, **Cloud Hosted** &
**Cloud Personal BYO** via `features/cloud/agent`, **IDE / HTML File Mode**, and the
**New Chat Launcher** in `app/agent_bench`) renders through this **single unified
conversation view (`UnifiedChatConversation`) and workbench tab (`UnifiedChatItem`)**.

All backends speak two uniform contracts:
- **Channel 1 (`crate::agent::contract::session_port::AgentSessionPort` + Local `po-agent`)**:
  Durable Runs, idempotent `request_id` submission with multimodal `InputPart`s
  (`Text`, `WorkspaceMention`, `Attachment`), cursor-resumable `RunEvent`s /
  reactive `live_snapshot` + `subscribe_wake`, `SessionClosePolicy`, and
  `MachineCapabilities`.
- **Channel 2 (`crate::workspace::Workspace::markdown_asset_bytes`)**:
  Machine-neutral media loading for inline Markdown images (`![alt](path)`),
  folded tool-group `ViewedImages` strips, and tool-output `MediaBlock` images —
  identical across LocalFS, Remote `russh` (`DeviceFolder`), and Cloud API.

---

## 1. End-to-End Unified Chat Architecture & High-FPS Scroll Pipeline

```text
Layer 1 ─ Unified Workbench Item & Conversation View (features/chat_session)
┌─ UnifiedChatItem (ONE AgentBenchItem for ALL 4 backends) ───────────────────┐
│  └── UnifiedChatConversation (ONE GPUI View — zero legacy panel/launcher)   │
│        ├── Port Mode:  UnifiedSessionController over Arc<dyn AgentSessionPort>
│        │                 ├── CloudHostedSessionPort (cloud-pi)              │
│        │                 ├── CloudByoSessionPort    (Personal BYO VM)       │
│        │                 └── RemoteAgentSessionPort (Other Computer russh)  │
│        └── Local Mode: LocalHostState over AgentSessionController (po-agent)│
└───────────────────────────────────────┬─────────────────────────────────────┘
                                        ▼
Layer 2 ─ Unified Session Shell (features/chat_session/shell.rs)
┌─ ChatSessionShell ──────────────────────────────────────────────────────────┐
│  ├── Header / TaskBar + StatusCard stack + DiagnosticsBlock                 │
│  ├── Conversation region ──► TranscriptView (lightweight relative stage)    │
│  └── Bottom Dock / ComposerView / ReadOnlyTaskDock / Compute & Recovery     │
└───────────────────────────────────────┬─────────────────────────────────────┘
                                        ▼
Layer 3 ─ Transcript Stage & Cached List Boundary (strict static/dynamic split)
┌─ TranscriptView (relative stage, key bindings, focus) ──────────────────────┐
│  ├─[1] TranscriptListView.cached(fill())  ◀── Retained Prepaint/Paint!      │
│  │      • Owns list() inside DocumentSelectionHost (built directly in render│
│  │      • Renders rows from non-entity Rc<RefCell<TranscriptModel>>         │
│  │      • NEVER reads scroll offset in render(); NEVER mutates on scroll    │
│  │      • Syncs viewport width into Rc<Cell<f32>> in prepaint               │
│  │      • Composer typing, dock updates, and 900ms scrollbar fade animations│
│  │        hit .cached(fill()) → 0 render_row calls, 0 layout, 0 paint!      │
│  │                                                                          │
│  └─[2] JumpLatestOverlay (independent uncached sibling Entity)              │
│         • Hosts TopFade (canvas paint-time), VerticalScrollbar (120fps fade)│
│           and floating "Jump to latest" pill                                │
│         • Notified by list.set_scroll_handler without waking TranscriptList │
└───────────────────────────────────────┬─────────────────────────────────────┘
                                        ▼
Layer 4 ─ Multi-Tier Bounded LRU Markdown Caches (desktop_agent/ui/agent_markdown/)
┌─ agent_markdown/ (cache.rs, blocks.rs, table.rs, code.rs, highlight.rs) ────┐
│  • Fast-path initial_window_cow(): 0 regex / 0 alloc on normal replies      │
│  • L1 AST Cache (512 LRU)           ──► Arc<Vec<Block>>                     │
│  • L2 PreparedInline Cache (1024)   ──► Arc<PreparedInline>                 │
│  • L2 TableColumnMetrics Cache (256)──► Arc<[f32]> (0 repeat shape_line)    │
│  • L2 PreparedCode Cache (256)      ──► Arc<PreparedCode>                   │
└───────────────────────────────────────┬─────────────────────────────────────┘
                                        ▼
Layer 5 ─ L3 TextLayout Cache & Document Selection (src/ui/rich_text/)
┌─ RichText + DocumentSelection + DocumentSelectionHost ──────────────────────┐
│  • L3 TextLayout Cache (1024 LRU via StyledText::with_layout)               │
│  • DocumentSelection uses register_quietly when inactive (0 entity writes)  │
└─────────────────────────────────────────────────────────────────────────────┘
```

---

## 2. Layering & Directory Contract (Minimal-Churn Layout)

```text
src/
├── agent/                                  ← Core contract & host runtime
│   ├── contract/session_port/              ← AgentSessionPort + MachineCapabilities + controls/wake/interaction
│   ├── host/remote_byo.rs                  ← Public facade for Personal BYO runner
│   └── runtimes/remote_byo_runner.rs       ← SSH/WebSocket Personal BYO streaming runner
│
├── ui/rich_text/                           ← Layer 5: RichText + L3 TextLayout LRU + DocumentSelection
│
└── features/
    ├── chat_session/                       ← Layer 1 & 2: THE SINGLE CHAT UI + CONTROLLER + ITEM
    │   ├── README.md                       ← This contract
    │   ├── mod.rs                          ← Layout tokens (680px / 24px / 20px), SubmitPrompt, bind_keys
    │   ├── controller.rs                   ← UnifiedSessionController over Arc<dyn AgentSessionPort>
    │   ├── conversation.rs                 ← UnifiedChatConversation: sole GPUI chat view
    │   ├── conversation_status.rs          ← Port status cards, diagnostics, dock banners, typing wake
    │   ├── conversation_ingestion.rs       ← Multimodal image staging, drag-drop, unified HTML File Mode
    │   ├── local_host.rs                   ← Local host (po-agent) routing & lifecycle bridge
    │   ├── local_compute.rs                ← Local ModelConnections & ManagedCompute wallet dock
    │   ├── local_status.rs                 ← Local readiness, display recovery & degraded recovery cards
    │   ├── local_ingestion.rs              ← Local workspace/external file ingestion & L1 SeededSubmission
    │   ├── presentation.rs                 ← Pure capability → view-model / TaskBar / tab presentation
    │   ├── item.rs                         ← UnifiedChatItem implementing AgentBenchItem for all 4 backends
    │   ├── shell.rs                        ← ChatSessionShell: ONLY chat page layout container
    │   ├── status_card.rs                  ← StatusCard + DiagnosticsBlock + reconnecting_notice
    │   ├── task_bar.rs                     ← TaskBar: started team-task status / owner / visibility bar
    │   ├── readonly_dock.rs                ← ReadOnlyTaskDock: teammate read-only footer
    │   ├── fixture.rs                      ← dev-capture recorded scenarios (UnifiedChatConversation)
    │   ├── composer/                       ← Shared primary Send/Stop button, runtime badge, VisibilityToggle
    │   └── tests/                          ← 3-Machine Parity Suite + migrated Local panel GPUI tests
    │
    ├── cloud/agent/                        ← Pure Cloud backend drivers (ZERO Chat UI views!)
    │   ├── session_port_adapter.rs         ← CloudHostedSessionPort (`cloud-pi`)
    │   ├── byo_port_adapter.rs             ← CloudByoSessionPort (Personal BYO VM)
    │   ├── picker.rs                       ← Cloud Hosted/BYO switcher attached via custom picker hook
    │   ├── chats.rs                        ← HostedChats Hub pool → returns UnifiedChatItem
    │   ├── controller.rs / history.rs / projection.rs / byo_store.rs / transcript_cache.rs
    │   └── parity_tests.rs                 ← Cloud Hosted & Personal BYO parity tests over UnifiedChatConversation
    │
    └── desktop_agent/                      ← Local host application engine + reusable shared primitives
        ├── application/                    ← AgentSessionController (with Tab item_id lease) + LocalAgentSessionPort
        ├── domain/                         ← Provider-neutral session controls, mentions, history targets
        ├── infrastructure/                 ← WindowUiRuntime + AgentHostClient + compute snapshot
        ├── workbench/chats.rs              ← AgentChats pool → returns UnifiedChatItem (workbench/item.rs retired)
        └── ui/                             ← Shared engines (panel/ permanently retired!)
            ├── chat_policy.rs / seeded.rs  ← Pure routing/compute/view-model policy & L1 handoff DTOs
            ├── transcript/                 ← Layer 3: Cached-stage virtualized transcript
            ├── agent_markdown/             ← Layer 4: Multi-tier cached Markdown engine
            ├── composer/ / pickers/ / docks/ / activity/ / elements/ / empty_state.rs
            └── agent_conversation_history/ / agent_theme.rs
```

---

## 3. Architectural Invariants & Guardrails

1. **Single Chat View & Single Workbench Item (Enforced by `tools/check-ui-boundaries.py`)**:
   - All four chat backends render through `UnifiedChatConversation` and mount in
     `AgentBench` through `UnifiedChatItem`.
   - Reintroducing `features/cloud/agent/{conversation.rs, item.rs, attachments.rs}`,
     `features/desktop_agent/ui/panel/{mod.rs, launcher.rs}`, or
     `features/desktop_agent/workbench/item.rs` is a hard CI boundary violation.
2. **One Outer Shell + Inner `.cached(fill())` List Boundary**:
   - `ChatSessionShell` is the sole outer layout container. Inside `TranscriptView`,
     `TranscriptListView` is isolated behind `.cached(fill())` while scroll-reactive
     chrome (`JumpLatestOverlay`) stays an uncached sibling so 120fps scrollbar fades
     and composer typing trigger **0 `render_row` calls**.
3. **Quiet Scroll Host (`TranscriptListView::render`)**:
   - Never read scroll offsets or mutate GPUI entities inside `render()`, `prepaint()`,
     `list.set_scroll_handler`, or `render_item`.
4. **Bounded Multi-Tier Markdown & `TextLayout` Caches**:
   - Pass `Arc<Vec<TextRun>>` + precomputed fingerprint + `.cache_width(...)` into
     `RichText::with_shared_runs` so scroll frames hit the L3 `TextLayout` cache with
     zero per-frame shaping.
5. **Capability-Driven Composer & Explicit Session Ownership**:
   - Composer controls render from `MachineCapabilities` and view-model flags.
   - Local tabs enforce Tab-level `item_id` leases inside `po-agent`; Cloud tabs
     enforce duplicate-open guards inside `Hub`. Legacy in-panel `"Start with an Agent"`
     fallback is permanently retired.
