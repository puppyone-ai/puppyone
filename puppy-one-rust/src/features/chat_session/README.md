# `features/chat_session` — Single Source of Truth for Chat Session UI & Pure Presentation Domain

Every chat conversation surface in PuppyOne (**Local Host** via `features/desktop_agent`,
**Remote Host** via `workspace/hosts::agent_session`, **Cloud Hosted** & **Cloud Personal BYO**
via `features/cloud/agent`, **IDE / HTML File Mode**, and the **New Chat Launcher** in
`app/agent_bench`) renders through this **single unified presentation layer**:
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

## 2. Full 5-Layer Unidirectional Architecture (Option B End-State)

Dependencies flow **strictly downward** (`Shell → AgentBench → chat_session → Symmetric Zero-UI Host Drivers → AgentRuntimeAdapter / Cloud Control Plane → po-contracts`). Neither `desktop_agent/` nor `cloud/agent/` owns Chat UI, and `cloud/` has **zero** imports from `desktop_agent/`.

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
Layer 3: Sole Chat Presentation Layer (src/features/chat_session/)
  ├── mod.rs                Single public facade + layout tokens (680px / 24px / 20px)
  ├── item.rs               UnifiedChatItem (ONE AgentBenchItem for ALL 4 backends)
  ├── controller.rs         UnifiedSessionController over Arc<dyn AgentSessionPort>
  ├── presentation.rs       Capability-driven projection → AgentChatViewModel / TaskBar
  ├── compute_dock.rs       Provider-scoped Billing / ManagedCompute / ModelConnections Dock
  ├── conversation/         UnifiedChatConversation + ChatSessionShell + TaskBar +
  │                         StatusCard + ReadOnlyTaskDock + ComposerSlots
  ├── local_bridge/         Thin adapter bridging Local AgentSessionController into
  │                         UnifiedChatConversation
  ├── domain/               100% pure Rust (ZERO gpui!): view_model, chat_policy,
  │                         session_controls (+ QuestionResolution), history_source
  │                         (ConversationHistorySource + ConversationHistoryState),
  │                         history_target, backend_routing, prompt_mentions,
  │                         activity_presentation, stream_presentation, turn_timeline,
  │                         seeded, error_presentation, markdown_policy, etc.
  └── ui/                   Sole reusable GPUI Chat primitives (ZERO features::cloud!):
                            transcript/ (cached list + JumpLatestOverlay), markdown/
                            (L1/L2 bounded LRU caches), composer/, docks/, pickers/,
                            history/ (HistoryBrowser), activity/, elements/,
                            empty_state.rs, provider_notices.rs, theme.rs
================================================================================
        │  Channel 1: AgentSessionPort + Local po-agent       │  Channel 2: Workspace
        ▼                                                     ▼
================================================================================
Layer 4: Three Symmetric Zero-UI Execution Host Drivers
  ┌─────────────────────────┐  ┌─────────────────────────┐  ┌─────────────────────────┐
  │ Local Host Driver       │  │ Remote Host Driver      │  │ Cloud Host Driver       │
  │ features/desktop_agent/ │  │ workspace/hosts/        │  │ features/cloud/agent/   │
  │ (ZERO ui/ directory!)   │  │   agent_session/        │  │ (ZERO desktop_agent!)   │
  │ · AgentSessionController│  │ · HostAgentSessionSvc   │  │ · CloudHostedSessionPort│
  │   (Tab item_id lease)   │  │ · russh subsystem       │  │   (`cloud-pi`)          │
  │ · ConversationHistory   │  │ · RemoteAgentSessionPort│  │ · CloudByoSessionPort   │
  │   Controller            │  │ · Turn FS-Diff          │  │   (Personal BYO VM)     │
  │ · LocalAgentSessionPort │  │                         │  │ · HostedChats + SWR     │
  │ · AgentChats →          │  │ + features/hosts/       │  │   TranscriptCache →     │
  │   UnifiedChatItem       │  │   agent_executor.rs     │  │   UnifiedChatItem       │
  └────────────┬────────────┘  └────────────┬────────────┘  └────────────┬────────────┘
               └─────────────────────┬──────┘                            │
                                     ▼                                   ▼
================================================================================
Layer 5: Unified Agent Runtime Engine & Cloud Control Plane
  Local & Remote (crates/po-agent + src/agent/)           Cloud (FastAPI + Sandbox)
  ├── AgentHostHandle / AgentSessionRuntime               ├── Control Plane (HTTPS + SSE)
  ├── AgentRuntimeAdapter trait (single provider bridge): │     Durable Sessions / Runs /
  │     · puppyone_agent (Built-in, ManagedBilled)        │     Managed AI Inference
  │     · codex / claude / opencode / pi / cursor /       ├── Sandbox (`cloud-pi`)
  │       hermes / workbuddy (CLI/ACP, BringOwn)          └── Personal BYO VM Runner
  └── Unified ModelConnections + ManagedCompute Wallet        (remote_byo_runner.rs)
================================================================================
                                      │
                                      ▼
================================================================================
Layer 6: Single Source of Truth Contracts (crates/po-contracts)
  src/agent/contract/
  ├── provider_catalog.rs   Canonical Provider IDs, Icons, Display Names, BillingMode
  ├── session_port/         AgentSessionPort, MachineCapabilities, ProviderCapability,
  │                         RunEvent, InputPart, ArtifactPolicy, SessionClosePolicy
  └── dto.rs / protocol.rs  Typed AgentProjection, Part, RuntimeInspection, Commands
================================================================================
```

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

## 4. Verified Final Directory Hierarchy

```text
src/
├── agent/
│   ├── contract/
│   │   ├── provider_catalog.rs             ← Single canonical Provider + BillingMode catalog
│   │   └── session_port/                   ← AgentSessionPort + MachineCapabilities + ProviderCapability
│   ├── model_connections/                  ← Unified ModelConnections + ManagedCompute authority
│   └── runtimes/                           ← Unified AgentRuntimeAdapter implementations
│
├── ui/rich_text/                           ← L3 TextLayout LRU + DocumentSelection
│
└── features/
    ├── chat_session/                       ← SOLE CHAT UI + PURE PRESENTATION DOMAIN
    │   ├── README.md                       ← This architecture contract
    │   ├── mod.rs                          ← Sole public facade + layout tokens + bind_keys
    │   ├── controller.rs                   ← UnifiedSessionController over Arc<dyn AgentSessionPort>
    │   ├── item.rs                         ← UnifiedChatItem (sole AgentBenchItem for all 4 backends)
    │   ├── presentation.rs                 ← Capability → view-model / TaskBar / tab presentation
    │   ├── compute_dock.rs                 ← Provider-scoped Billing/Compute Dock + filter_launcher_inspection
    │   ├── fixture.rs                      ← [dev-capture] recorded scenarios
    │   ├── conversation/                   ← UnifiedChatConversation + shell + status + task_bar +
    │   │                                      readonly_dock + ingestion + composer_slots
    │   ├── local_bridge/                   ← Thin adapter bridging Local AgentSessionController
    │   ├── domain/                         ← 100% pure Rust (ZERO gpui!):
    │   │   ├── view_model.rs               ← AgentChatViewModel derivation
    │   │   ├── chat_policy.rs              ← Routing / compute / view-model policy
    │   │   ├── history_source.rs           ← ConversationHistorySource + ConversationHistoryState
    │   │   ├── session_controls.rs         ← Session controls + QuestionResolution
    │   │   ├── history_target.rs / backend_routing.rs / prompt_mentions.rs / seeded.rs
    │   │   ├── activity_presentation.rs / command_summary.rs / degraded_recovery.rs
    │   │   ├── error_presentation.rs / history_presentation.rs / markdown_policy.rs
    │   │   ├── panel_presentation.rs / stream_presentation.rs / tool_evidence.rs
    │   │   ├── turn_timeline.rs / ui_state.rs / tests.rs
    │   ├── ui/                             ← Reusable GPUI Chat primitives (ZERO features::cloud!):
    │   │   ├── transcript/                 ← Cached-stage virtualized transcript + message_footer
    │   │   ├── markdown/                   ← Multi-tier cached Markdown engine + artifact cards
    │   │   ├── composer/                   ← ComposerView + attachments + toolbar
    │   │   ├── docks/                      ← Approvals, Questions, Plan docks
    │   │   ├── pickers/                    ← SessionPickers + session_menu + reasoning_slider
    │   │   ├── history/                    ← HistoryBrowser (host-agnostic over ConversationHistorySource)
    │   │   ├── activity/ / elements/ / empty_state.rs / provider_notices.rs / theme.rs
    │   │   ├── tool_group_presentation.rs / tests/
    │   └── tests/                          ← 3-Machine Parity Suite + Local panel GPUI tests
    │
    ├── desktop_agent/                      ← ZERO-UI Local Host driver (symmetric with cloud/agent)
    │   ├── mod.rs                          ← Pure Local Host backend facade (ZERO UI exports)
    │   ├── application/                    ← AgentSessionController (Tab item_id lease),
    │   │                                      ConversationHistoryController, LocalAgentSessionPort
    │   ├── domain/                         ← Pure Local Host domain ONLY (provider_routing,
    │   │                                      session_open_error, workspace_path)
    │   ├── infrastructure/                 ← WindowUiRuntime + AgentHostClient
    │   └── workbench/                      ← AgentChats → UnifiedChatItem + history integration tests
    │
    └── cloud/agent/                        ← ZERO-UI Cloud Host driver (ZERO desktop_agent imports!)
        ├── session_port_adapter.rs         ← CloudHostedSessionPort (`cloud-pi`)
        ├── byo_port_adapter.rs             ← CloudByoSessionPort (Personal BYO VM)
        ├── picker.rs                       ← Cloud Hosted/BYO switcher via custom picker hook
        ├── chats.rs                        ← HostedChats Hub pool → UnifiedChatItem
        ├── controller.rs / history.rs / projection.rs / byo_store.rs / transcript_cache.rs
        └── parity_tests.rs                 ← Cloud Hosted & Personal BYO parity tests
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
   - Every cross-feature import goes through `features/<name>/mod.rs` (no `deep_feature_imports`).
3. **Provider-Scoped Billing & Capability-Driven UI**:
   - Billing/compute availability derives from `ProviderCapability::billing` (`ProviderBillingMode::ManagedBilled` vs `BringOwn`) and `Capability::ModelConnections`, never from `Local` vs `Cloud`.
4. **High-FPS Transcript & Quiet Scroll Host**:
   - `TranscriptListView` stays isolated behind `.cached(fill())` while `JumpLatestOverlay` remains an uncached sibling. Never mutate entities or read scroll offsets inside `render()` / `prepaint()` / `render_item`.
