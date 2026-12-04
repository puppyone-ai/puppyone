# `features/chat_session` — Single Source of Truth for Chat Session UI

Every chat conversation surface in PuppyOne (**Local Agent** via `features/desktop_agent`,
**Remote Host Agent** via `workspace/hosts::agent_session`, **Cloud Agent** via
`features/cloud/agent`, and the **New Chat Launcher** in `app/agent_bench`)
renders through this shared presentation layer and speaks two uniform contracts:
- **Channel 1 (`crate::agent::contract::session_port::AgentSessionPort`)**:
  Durable Runs, idempotent `request_id` submission with multimodal `InputPart`s
  (`Text`, `WorkspaceMention`, `Attachment`), cursor-resumable `RunEvent`s
  (`after_seq`), and `MachineCapabilities`.
- **Channel 2 (`crate::workspace::Workspace::markdown_asset_bytes`)**:
  Machine-neutral media loading for inline Markdown images (`![alt](path)`),
  folded tool-group `ViewedImages` strips, and tool-output `MediaBlock` images —
  identical across LocalFS, Remote `russh` (`DeviceFolder`), and Cloud API.

---

## 1. End-to-End Chat Rendering & High-FPS Scroll Architecture

High-frequency trackpad scrolling (60–120Hz) in long conversations requires
eliminating both **unrelated subtree redraws** (composer typing, blinking
cursors, 900ms scrollbar fade animations) and **per-frame row/text rebuilding**
(Markdown parsing, inline flattening, CoreText table shaping, syntax `TextRun`
cloning, and `StyledText` `shape_text` / `resolve_font`).

The architecture below achieves 120fps on our active `vendor/gpui-pre` backend
today AND satisfies every `gpui-fast` scroll-layer compositing invariant
(`Decision::Composite` + `Mode::Extend`) when `gpui-kit/gpui-fast` is enabled:

```text
Layer 1 ─ Session Adapters (Thin Adapters — protocol & state projection only)
┌─────────────────────────────┐        ┌─────────────────────────────┐
│ features/desktop_agent/ui/  │        │ features/cloud/agent/       │
│ panel/                      │        │ conversation.rs             │
└──────────────┬──────────────┘        └──────────────┬──────────────┘
               └──────────────────┬───────────────────┘
                                  ▼
Layer 2 ─ Unified Session Shell (features/chat_session/shell.rs)
┌─ ChatSessionShell ──────────────────────────────────────────────────────
│  ├── Header / TaskBar + StatusCard stack
│  ├── Conversation region ──► TranscriptView (lightweight relative stage)
│  └── Bottom Dock / ComposerView / ReadOnlyTaskDock
└─────────────────────────────────────────────────────────────────────────
                                  │
                                  ▼
Layer 3 ─ Transcript Stage & Cached List Boundary (strict static/dynamic split)
┌─ TranscriptView (relative stage, key bindings, focus) ──────────────────
│  ├─[1] TranscriptListView.cached(fill())  ◀── Retained Prepaint/Paint!
│  │      • Owns list() inside DocumentSelectionHost (built directly in render)
│  │      • Renders rows from non-entity Rc<RefCell<TranscriptModel>>
│  │      • NEVER reads scroll offset in render(); NEVER mutates entities on scroll
│  │      • Syncs viewport width into Rc<Cell<f32>> in prepaint (0 entity write)
│  │      • Composer typing, dock updates, and 900ms scrollbar fade animations
│  │        hit .cached(fill()) → 0 render_row calls, 0 layout, 0 paint!
│  │      • Satisfies all gpui-fast scroll-layer invariants (0 owner_animating)
│  │
│  └─[2] JumpLatestOverlay (independent uncached sibling Entity)
│         • Hosts TopFade (canvas paint-time), VerticalScrollbar (120fps fade),
│           and floating "Jump to latest" pill
│         • Notified by list.set_scroll_handler without waking TranscriptListView
└─────────────────────────────────────────────────────────────────────────
                                  │  (only visible rows during active wheel scroll)
                                  ▼
Layer 4 ─ Multi-Tier Bounded LRU Markdown Caches (agent_markdown/)
┌─ agent_markdown/ (cache.rs, blocks.rs, table.rs, code.rs, highlight.rs) ─
│  • Fast-path initial_window_cow(): 0 regex / 0 alloc on normal replies
│  • L1 AST Cache (512 LRU)           ──► Arc<Vec<Block>>
│  • L2 PreparedInline Cache (1024)   ──► Arc<PreparedInline> (SharedString +
│                                         Arc<Vec<TextRun>> + fingerprint)
│  • L2 TableColumnMetrics Cache (256)──► Arc<[f32]> (0 repeat shape_line)
│  • L2 PreparedCode Cache (256)      ──► Arc<PreparedCode> (tab-expanded +
│                                         Arc<Vec<TextRun>> + fingerprint)
└─────────────────────────────────────────────────────────────────────────
                                  │
                                  ▼
Layer 5 ─ L3 TextLayout Cache & Document Selection (src/ui/rich_text/)
┌─ RichText + DocumentSelection + DocumentSelectionHost ──────────────────
│  • L3 TextLayout Cache (1024 LRU via StyledText::with_layout):
│    scroll frames reuse shaped WrappedLines → 0 Vec<TextRun> clone,
│    0 with_runs validation, 0 shape_text, 0 resolve_font Mutex locks!
│    Automatically invalidates on width / scale_factor / theme / text change.
│  • DocumentSelection uses register_quietly when inactive (0 entity writes)
│    and retains/shifts per-row geometry via visual_offset on composited rows.
└─────────────────────────────────────────────────────────────────────────
```

---

## 2. Layering & Directory Contract

Dependencies flow **downwards only**:
`Adapters → chat_session::shell → transcript → agent_markdown → ui::rich_text`.

```text
src/
├── ui/                                     ← Layer 5: Generic GPUI primitives
│   └── rich_text/
│       ├── element.rs                      ← RichText + L3 bounded TextLayout LRU cache
│       ├── selection.rs                    ← DocumentSelection + per-row retained SelectionFrame
│       ├── host.rs                         ← DocumentSelectionHost (lazy scroll_y + on_bounds hook)
│       ├── geometry.rs / boundary.rs       ← Selection hit-test & offscreen copy boundaries
│
└── features/
    ├── chat_session/                       ← Layer 2: UNIFIED SESSION CONTROLLER, CONVERSATION & SHELL
    │   ├── README.md                       ← This contract
    │   ├── mod.rs                          ← Layout metrics (680px column, 24px gutter, 20px dock) + public facade
    │   ├── controller.rs                   ← UnifiedSessionController over Arc<dyn AgentSessionPort> (Channel 1)
    │   ├── conversation.rs                 ← UnifiedChatConversation: capability-driven GPUI view + Channel 2 media
    │   ├── presentation.rs                 ← Pure capability -> view-model / TaskBar / tab presentation mapping
    │   ├── item.rs                         ← UnifiedChatItem implementing AgentBenchItem for any machine port
    │   ├── shell.rs                        ← ChatSessionShell: ONLY chat page layout container
    │   ├── status_card.rs                  ← StatusCard + DiagnosticsDrawer + reconnecting_notice
    │   ├── task_bar.rs                     ← TaskBar: started team-task status / owner / visibility bar
    │   ├── readonly_dock.rs                ← ReadOnlyTaskDock: teammate read-only footer
    │   ├── tests.rs                        ← 3-Machine Parity Test Suite (Local + Remote russh + Cloud)
    │   └── composer/
    │       ├── mod.rs                      ← Shared primary Send/Stop button + fixed-runtime badge
    │       └── visibility_toggle.rs        ← Shared "Team visible | Only me" segmented toggle
    │
    ├── desktop_agent/ui/                   ← Layer 1A (panel/) + Shared Engines (Phase 1 location)
    │   ├── panel/                          ← Thin local adapter → renders via ChatSessionShell
    │   ├── transcript/                     ← Layer 3: Cached-stage virtualized transcript
    │   │   ├── view.rs                     ← TranscriptView stage + TranscriptListView.cached(fill())
    │   │   ├── scroll_state.rs             ← Non-entity ScrollBridge (Rc<Cell<...>> width/unread/has_rows)
    │   │   ├── jump_latest.rs              ← Sibling JumpLatestOverlay (TopFade + Scrollbar + Jump pill)
    │   │   ├── fade.rs                     ← Paint-time canvas top scroll fade
    │   │   ├── sync.rs                     ← Incremental row diff, signatures & ListState::splice/remeasure
    │   │   ├── parts.rs / user_message.rs / assistant_message.rs / message_footer.rs
    │   │   ├── turn_header.rs / activity.rs / live_tail.rs / stream.rs
    │   │   └── tests/
    │   │       ├── scroll_compositing.rs   ← Guardrails: 0 row renders on chrome/scrollbar redraw + L3 hit rate
    │   │       ├── selection.rs            ← Cross-message drag, double-click & Copy inside .cached()
    │   │       └── streaming.rs            ← Streaming presentation & follow-tail stability
    │   └── agent_markdown/                 ← Layer 4: Multi-tier cached Markdown engine
    │       ├── cache.rs                    ← Bounded LRU caches (AST, PreparedInline, TableMetrics, PreparedCode)
    │       ├── parse.rs / ast.rs / autolink.rs / reference.rs
    │       └── blocks.rs / inline.rs / chips.rs / table.rs / code.rs / highlight.rs / mermaid.rs
    │
    ├── cloud/agent/                        ← Layer 1B: CLOUD AGENT ADAPTER (ZERO PRIVATE SHELL PIXELS)
    │   └── conversation.rs                 ← Thin cloud adapter → renders via ChatSessionShell
    │
    └── (app/agent_bench/composer.rs)       ← Launcher composer → consumes chat_session::composer
```

> **Phase 2 Consolidation Roadmap**: Once `agent_theme` and `desktop_agent::ui::elements`
> are decoupled from Local-only types, `transcript/` and `agent_markdown/` will move
> upward into `features/chat_session/{transcript,markdown}/`.

---

## 3. Architectural Invariants & Scroll Performance Guardrails

1. **One Outer Shell + Inner `.cached(fill())` List Boundary**: Neither
   `desktop_agent::ui::panel` nor `cloud::agent::conversation` may hand-roll its
   own outer column padding, dock wrapper, or status-card wrapper. Both mount
   `TranscriptView` via [`ChatSessionShell::new`]. Inside `TranscriptView`,
   `TranscriptListView` is isolated behind `.cached(fill())` while
   scroll-reactive chrome (`JumpLatestOverlay` with `TopFade` + `Scrollbar`)
   lives as an **uncached sibling** so 120fps scrollbar fade animations and
   composer typing never trigger `render_row`.
2. **Quiet Scroll Host (`TranscriptListView::render`)**:
   - **NEVER** read `list.scroll_px_offset_for_scrollbar()`,
     `list.max_offset_for_scrollbar()`, or `list.logical_scroll_top()` inside
     `TranscriptListView::render()`.
   - **NEVER** wrap `list(...)` inside `with_bounds` or construct `list(...)`
     during `prepaint`.
   - **NEVER** call `weak.update(...)` or `cx.notify()` on `TranscriptView` /
     `TranscriptListView` inside `list.set_scroll_handler`, `prepaint`, or
     `list`'s `render_item` callback — read/render rows through non-entity
     `Rc<RefCell<TranscriptModel>>` and `ScrollBridge`.
3. **Selection Quietness & Held-Row Fidelity**: `DocumentSelectionHost` reads
   `scroll_y` lazily inside `prepaint` (never `render`), relies on
   `TextSelectionHandle::register_quietly` when no selection is active, binds
   selection notifications directly to `TranscriptListView`, and retains/shifts
   per-row hit-test runs via `visual_offset` across composited frames.
4. **Bounded Multi-Tier Markdown & `TextLayout` Caches**:
   - Never run repeat per-cell CoreText `shape_line`, inline `flatten`,
     syntax `TextRun` allocation, or `StyledText::shape_text` on unchanged
     paragraphs/code blocks/tables during scroll.
   - Pass `Arc<Vec<TextRun>>` + precomputed fingerprint + `.cache_width(...)`
     into `RichText::with_shared_runs` so scroll frames hit the L3 `TextLayout`
     cache (`StyledText::with_layout`) with zero shaping and automatic
     invalidation on resize, DPI change, theme switch, or streaming edits.
   - Keep all thread-local render caches bounded with LRU eviction (never
     full-table `cache.clear()` thrashing on long sessions).
5. **Capability-Driven Composer & Thin Adapters**: Controls in the composer
   bottom row render strictly from capabilities (`accepts_files`,
   `team_visibility`, `session_controls`, `show_runtime_badge`). Protocol
   controllers and state projections stay in `desktop_agent` and `cloud/agent`;
   layout pixels and card styling stay in `chat_session`.
