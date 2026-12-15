# Window Dual-Core, Two-Channel Three-Machine & Dual-Plane Cloud Architecture (`src/app/`)

`Shell` (`src/app/mod.rs`) is the lean composition root of a PuppyOne window. Both
perspectives — **IDE View** (`WorkspaceView::Files`) and **ADE View**
(`WorkspaceView::Agent`) — run over the exact same **Two-Channel × Three-Machine
System Topology**, the **symmetric Dual-Core runtime** (`AgentCore` ↔ `ContextCore`),
the **Atomic Multi-Machine Navigation Contract**, and the **Dual-Plane Cloud
Architecture** (Control Plane vs. Compute/Sandbox Plane). IDE View is simply a
Files-first single-machine projection over the same pools and invariants.

---

## 0. Two-Channel × Three-Machine System Topology (Best-Practice Contract)

Every machine PuppyOne connects to — **This Mac (`MachineId::Local`)**,
**Other Computers / Self-Hosted VPS (`MachineId::Remote`)**, and **Qubits Cloud
Machines (`MachineId::Cloud`)** — is peer-equivalent to the UI. The client talks
to every machine exclusively across **two parallel logical channels**
(*One Logical Protocol, Multiple Transports*):

```text
                     +----------------------------------------------+
                     |      PuppyOne Desktop Client (Rust GPUI)     |
                     |  Left Sidebar  |  Unified Chat  |  Right Files|
                     |  (Zero machine branching; reads Capabilities)|
                     +----------+------------------------+----------+
                                |                        |
          +---------------------v-------+      +---------v---------------------+
          | Channel 1: AgentSessionPort |      | Channel 2: Workspace / Media  |
          | (po-contracts::agent::      |      | (po-workspace::ports::        |
          |  contract::session_port)    |      |  DataPort + ResourcePort)     |
          | · Durable Run + after_seq   |      | · list / read / write / watch |
          | · SubmitTurn (Text/Mention/ |      | · markdown_asset_bytes (img)  |
          |   Attachment) + ImageBlock  |      | · attachment staging + Git    |
          | · MachineCapabilities       |      |                               |
          +------+--------+--------+----+      +----+--------+--------+--------+
                 |        |        |                |        |        |
        [In-Process]  [russh]  [HTTPS+SSE]     [LocalFS]  [russh]  [Cloud API]
                 |        |        |                |        |        |
                 v        |        | +--------------+        |        |
     +-------------------+ |       | | +-------------------+ |        | +--------------------------+
     | Machine A: Local  |<--------+ | | Machine B: Remote |<---------+ | Machine C: Cloud Machine |
     | (This Mac / PC)   | |       | | | (Other PC / VPS)  | |        | | (Hosted Sandbox)         |
     +-------------------+ |       | | +-------------------+ |        | +--------------------------+
     | In-process Control| |       | | | Single-binary Rust| |        | | Outside Sandbox: FastAPI |
     | Plane (0 network) | |       | | | Host Daemon       | |        | | Control Plane + DB +     |
     +-------------------+ |       | | | (workspace/hosts) | |        | | Managed AI Inference     |
     | Machine Providers:| |       | | +-------------------+ |        | +--------------------------+
     | · Built-in (Rust) | |       | | | Machine Providers:| |        | | Inside Sandbox (offline, |
     | · Claude / Codex  | |       | | | · Built-in (Rust) | |        | | zero API keys):          |
     | · Cursor / ACP    | |       | | | · Claude / Codex  | |        | | · cloud-pi (text+image)  |
     +-------------------+ |       | | | · Cursor / ACP    | |        | |   (policy-scoped single  |
                           +-------+ | +-------------------+ |        | |    provider via Caps)    |
                                     +-----------------------+        | +--------------------------+
```

### Architectural Invariants Across Both Channels
1. **One Logical Protocol, Multiple Transports**:
   - **Channel 1 (`po-contracts::agent::contract::session_port`)** is one
     contract for every machine: `submit` (idempotent by `request_id`; the
     turn's durable run is the receipt), `control` on that run, `status`
     (`SessionStatus`), and a **revisioned display feed**
     (`read_display(session, after_revision)` → patches, or the whole display
     when the reader is behind; survives reconnects, tab closes, and device
     switches), with rich **multimodal `InputPart` payloads** (`Text`,
     `WorkspaceMention`, `Attachment`), **structured tool-output `MediaBlock`
     images**, and explicit **`MachineCapabilities`**. Machines that speak
     runs on the wire (another computer: durable runs + `after_seq` cursor
     events) implement `RunSource`; their adapter builds the display from
     them (`RunSessions`).
   - Local execution runs over an **in-process transport** (zero localhost HTTP
     overhead), remote hosts multiplex over the existing encrypted **`russh`
     channel** (`puppyone-agent-session` subsystem in `src/workspace/hosts/`),
     and Cloud Machines run over **HTTPS + cursor SSE**.
2. **Channel 2 (`Workspace` / `ResourcePort`) Owns All File & Media Reads**:
   - Neither `TranscriptView` nor `agent_markdown` may bypass `Workspace` with
     direct `std::fs` / `Path::is_file()` checks when a `Workspace` is attached.
   - Inline Markdown images (`![alt](path)`), folded tool-group `ViewedImages`
     strips, and preview downloads all resolve through
     `Workspace::markdown_asset_bytes` (LocalFS, `DeviceFolder` over `russh`, or
     Cloud File API) with bounded LRU caching.
3. **Capabilities Over Branching**:
   - Vendor licensing constraints (e.g., Cloud sandboxes hosting only PuppyOne's
     own `cloud-pi` while personal machines also expose Claude/Codex/Cursor/ACP)
     are expressed strictly as `MachineCapabilities` data — never as separate
     chat UI implementations.
   - `features/chat_session/{session,conversation}/` + `{presentation,item}.rs`
     implement the one session client (`UnifiedSessionController`),
     `UnifiedChatConversation`, and `UnifiedChatItem` (`AgentBenchItem`) directly
     over `Arc<dyn AgentSessionPort>` and `Option<WorkspaceMediaSource>`; every
     adapter in `features/session_ports/` passes
     `agent::contract::session_port::conformance` (and the 3-machine parity
     suite in `features/chat_session/tests/`).
   - `main.rs` wires `features/hosts/agent_executor.rs` (`RuntimeHostAgentExecutor`
     backed by `po-agent`'s `AgentHostHandle`) into `po-workspace`'s
     `HostService::set_agent_executor` / `process::run_with_agent_executor` at
     the composition root so Remote Host `russh` sessions drive real host-installed
     Agent runtimes strictly within host-resolved granted folder roots.
   - **Non-blocking event-driven Channel 1 streaming** (zero whole-turn blocking
     and zero `ResumeSession` polling on the hot path):
     - `po-contracts`'s `IncrementalRunProjector` diffs live `AgentProjection`
       snapshots (updated in-memory via `AgentProjection::apply(&display_patch)`)
       into UTF-8-safe `TextDelta`, `ToolStarted`/`ToolUpdated`/`ToolCompleted`
       (preserving `ActivityMedia`), `StateChanged`, and `Terminal` events.
     - `features/hosts/agent_executor.rs` (`SessionFrameDispatcher` +
       `AgentHostRuntimeDriver`) attaches via `AttachSession`, consumes
       `SessionFrame::Delta` in strict FIFO order on a dedicated worker thread,
       emits incremental deltas straight into `HostRunSink`, and sends
       `AcknowledgeFeed` per frame — reserving one-shot `ResumeSession` strictly
       for `ResyncRequired` / revision-gap recovery.
     - `HostAgentSessionService` returns immediately from `Submit` /
       `ResolveApproval` in `HostExecutionMode::Streaming` and wakes
       long-polling `PollEvents` clients via lost-wakeup-free `Condvar` epochs
       (re-checking `Capability::Agent` and connection liveness during wait),
       while `Control(Stop)` interrupts mid-stream and ignores stale late
       worker writes. `LocalAgentSessionPort` hands a turn to the engine and
       returns at once; the chat is woken (`subscribe_wake`) whenever the
       engine's display or status changes and reads the feed.
   - **Unified 5-Layer Chat Artifact Architecture (Policy + Turn FS-Diff + Sandboxed Preview)**:
     - **Layer 1 — Single-Source-of-Truth Policy (`po-contracts::agent::contract::session_port::artifact_policy`)**:
       `ArtifactPolicy` (`ArtifactCategory`, `ChatBlockPresentation`, `ClickTargetSurface`,
       `auto_surface_from_fs_diff`) defines canonical icons, badges, standalone-vs-inline Chat
       presentation, noisy-path filtering, Markdown explicit-link deduplication, and Right Sidebar
       click routing across all 11 file/artifact categories (`Image`, `Html`, `InlineDiagram`,
       `Document`, `TableData`, `Media`, `Whiteboard`, `Code`, `WebUrl`, `Directory`, `Binary`).
       `RunArtifact` (`ArtifactKind`, `ArtifactSource`, `content_revision`, optional
       `preview_png_base64` for 0-compute-wake sleeping Cloud history) and
       `RunEventKind::ArtifactPublished` carry lightweight metadata across Channel 1 while full
       bytes stay on Channel 2 (`Workspace` / `WorkspaceMediaSource`).
     - **Layer 2 — Provider-Agnostic Turn FS-Diff Discovery (`po-workspace::hosts::agent_session::artifact_discovery` + `po-agent`)**:
       Both `HostAgentSessionService` (Remote Host) and `AgentSessionRuntime` (Local Codex /
       Claude / Cursor / ACP / Built-in) capture bounded pre/post-turn `WorkspaceArtifactSnapshot`s
       (ignoring `.git`, `node_modules`, `target`, `dist`, symlinks, and source code) so newly
       created or modified visual/document/data files written via shell commands (`cat > demo.html`,
       `python plot.py`, `tee`, etc.) surface reliably — while deduplicating against files already
       reported by structured tools or explicitly linked in the assistant's Markdown reply.
     - **Layer 3 — Sandboxed Offscreen Preview Engine (`render_service/html_snapshot.rs`)**:
       Runs untrusted HTML offscreen in a dedicated two-layer sandboxed hidden `WebHost`
       (`<iframe sandbox="allow-scripts">` with opaque null origin and strict zero-network
       `INNER_SANDBOX_CSP`, leaving Mermaid/KaTeX's `POLICY` untouched) and caches crisp GPU
       `RenderImage` snapshots for smooth 120fps GPUI transcript scrolling.
     - **Layer 4 — Thin GPUI Chat Presentation (`agent_markdown/{chips,artifact_card,inline_images}.rs` + `activity/viewed_images.rs`)**:
       Standalone Markdown links to workspace `.html`, image, `.pdf`/`.md`/Office, `.csv`/DB,
       media, and whiteboard files upgrade in-place into visual or structured preview cards via
       `ArtifactPolicy` (while code files and multi-link rows stay compact chips); fenced
       ```` ```html ```` / ```` ```svg ```` blocks render `[Preview | View source]` cards; folded
       tool groups surface unlinked turn outputs in the Turn Artifact Strip.
     - **Layer 5 — Interactive Right Sidebar Viewers (`right_sidebar` + `file_bench/viewers`)**:
       Clicking any Chat card or chip routes via `OpenAgentFile` / `OpenAgentUrl` into the
       appropriate Right Sidebar surface (`Surface::Preview` for interactive `HtmlViewer` /
       `ImageViewer` / `PdfViewer` / `MarkdownViewer` / `CsvViewer` / `MediaViewer` / `CodeViewer`,
       `Surface::Browser` for URLs, `Surface::Files` for directories).

### Crate & Directory Layering (Compiler-Enforced Downward Dependencies)

```text
Layer 4: Outer Perspectives & Views (stateless projections — never mutate in render)
         AgentSidebar / ContextDrawer / FilesBrowser / FilesRightShell / WindowChrome
─────────────────────────────────────────────────────────────────────────────────────
Layer 3: Window Orchestration, Atomic Navigation & Intent Wake Router
         Shell + ActiveContext (generation-fenced) + Sessions + IntentWakeRouter
         + command/{route,events,pump}.rs
─────────────────────────────────────────────────────────────────────────────────────
Layer 2: Unified Chat Presentation Layer + Symmetric Zero-UI Host Drivers
         ├── Sole Chat UI & Pure Presentation Domain (features/chat_session/)
         │     UnifiedChatItem + UnifiedChatConversation + ChatSessionShell
         │     + Provider-scoped compute_dock.rs + domain/ (pure Rust) + ui/ (GPUI)
         │     (shared by Local, Remote Host, Cloud Hosted, Cloud Personal BYO,
         │      File Mode, and L1 New Thread Launcher)
         ├── AgentCore — one session client over AgentSessionPort (Channel 1),
         │   one adapter per machine in features/session_ports/:
         │     · this computer:    session_ports/local/ (the po-agent engine)
         │     · another computer: session_ports/remote_host/ over
         │                         workspace/hosts/agent_session/ (+ hosts/agent_executor.rs there)
         │     · Cloud:            session_ports/cloud_computer/ (Cloud Computer Host)
         │     + AgentBench (contribution-neutral) + MachinePool::ControlPlane
         │     + TranscriptCache (in-memory LRU + atomic on-disk SWR)
         └── ContextCore (Channel 2 — Workspace / ResourcePort)
               Documents + MachinePool::ComputeState + WorkspacePool (LRU Arc<Workspace>)
─────────────────────────────────────────────────────────────────────────────────────
Layer 1: Unified Agent Runtime Engine & Canonical Contracts (po-agent / po-contracts)
         · po-contracts::agent::contract::provider_catalog (canonical Provider IDs,
           icons, display names, and ProviderBillingMode::{ManagedBilled, BringOwn})
         · po-contracts::agent::contract::session_port (AgentSessionPort,
           MachineCapabilities, ProviderCapability, ArtifactPolicy)
         · Unified AgentRuntimeAdapter implementations across Local & Remote
```

---

## 0.5. Orthogonal Host × Provider × Billing Architecture (End-State Blueprint)

**Core Rule**: Billing is strictly **Provider-scoped**, never Host-scoped (`Local` vs. `Cloud`).
Every Agent Provider is registered once in `po-contracts::agent::contract::provider_catalog`:

- **Execution Host Axis (Where)**: `Local` (`This Mac`) / `RemoteHost` (`russh`) / `Cloud` (`Sandbox / VM`)
- **Agent Provider & Billing Axis (Who)**:
  - **PuppyOne Built-in Agent (`puppyone-agent` / `cloud-pi`)** → `ProviderBillingMode::ManagedBilled`
    - Billed through PuppyOne Wallet / `ManagedCompute` on **ALL** hosts (Local, Remote, and Cloud).
    - Declares `Capability::ModelConnections`, which drives `features/chat_session/compute_dock.rs`.
  - **3rd-Party CLI / ACP Providers (`codex`, `claude`, `opencode`, `pi`, `cursor`, `hermes`, `workbuddy`)** → `ProviderBillingMode::BringOwn`
    - Unbilled by PuppyOne on **ALL** hosts (Local, Remote, and Cloud Personal BYO); uses the user's own CLI login / API key.

```text
                  ┌──────────────────────────────────────────┐
                  │  Layer 1-2: Shell & AgentBench Launcher  │
                  │  src/app/ · src/features/agent_bench/    │
                  └────────────────────┬─────────────────────┘
                                       ▼
                  ┌──────────────────────────────────────────┐
                  │  Layer 3: Sole Chat Presentation Layer   │
                  │  src/features/chat_session/              │
                  │  · UnifiedChatItem & Conversation        │
                  │  · compute_dock.rs (Provider-driven!)    │
                  │  · domain/ (100% pure Rust, zero gpui)   │
                  │  · ui/     (GPUI primitives, zero cloud) │
                  └──────┬─────────────┬──────────────┬──────┘
                         │             │              │
             ┌───────────▼───┐  ┌──────▼───────┐  ┌──▼───────────────┐
             │ session_ports │  │session_ports │  │ session_ports/   │
             │ /local        │  │/remote_host  │  │ cloud_computer   │
             │ (po-agent     │  │(SSH Channel 1│  │ (Cloud Computer  │
             │  engine)      │  │ client)      │  │  Host Channel 1) │
             └───────┬───────┘  └──────┬───────┘  └────────┬─────────┘
                     └────────┬────────┘                   │
                              ▼                            ▼
             ┌──────────────────────────────┐  ┌───────────────────────┐
             │ po-agent AgentRuntimeAdapter │  │ Cloud Control Plane + │
             │ · puppyone_agent (Billed)    │  │ Sandbox (`cloud-pi`,  │
             │ · CLI/ACP runtimes (BringOwn)│  │ Billed) / BYO VM      │
             └──────────────┬───────────────┘  │ (BringOwn)            │
                            └────────┬─────────┘
                                     ▼
             ┌──────────────────────────────────────────────┐
             │ po-contracts::agent::contract                │
             │ · provider_catalog (ProviderBillingMode)     │
             │ · session_port (AgentSessionPort + Caps)     │
             └──────────────────────────────────────────────┘
```

For the complete directory hierarchy and high-FPS transcript caching design, see
`src/features/chat_session/README.md`.
               + ExplorerSession (retained SWR trees) + EditorArea + ContextTools
─────────────────────────────────────────────────────────────────────────────────────
Layer 1: Foundation Crates & Ports (compiler-enforced downward dependencies)
         po-contracts (agent::contract::{session_port, dto}, workspace::contracts)
           ← po-platform
           ← po-workspace (local, cloud, hosts::{protocol, agent_session, device}, ports)
           ← po-agent (domain, application, runtimes, protocols)
           ← po-ui & po-file-bench
           ← po-app (features::{chat_session, desktop_agent, cloud, agent_bench}, app)
```

---

## 1. Dual-Plane Cloud Architecture (Control Plane vs. Compute Plane)

Cloud-native Chat **must never** wait for a sleeping Cloud Sandbox/Workbench to
boot before rendering historical conversations or accepting user input. Every
Cloud Machine is modeled as **two strictly decoupled planes** that share one
deterministic `StorageId` (`workspace::cloud::storage_identity(&binding, project_id)`):

```text
+---------------------------------------------------------------------------------+
|                              PuppyOne Desktop UI                                |
|                                                                                 |
|  [Left Sidebar]           [Main Canvas: Chat]          [Right Sidebar Drawer]   |
|  - Machines & Sessions     - Transcript / SSE / Input   - Files / Screen / Web  |
|  (Control Plane only)      (0ms open — never blocked)   (Compute Plane on open) |
+-----------+------------------------+-----------------------------+--------------+
            |                        |                             |
            v                        v                             v
+-----------------------------------+    +----------------------------------------+
|  Chat Control Plane (Always Hot)  |    |  Compute / Sandbox Plane (On-Demand)   |
|  Identity: (storage, binding)     |    |  FSM: Sleeping -> Waking(gen)          |
|                                   |    |                -> Live(workbench_id)   |
|  - Hub created synchronously @0ms |<===|                -> Failed(reason)       |
|  - TranscriptCache SWR @0ms       |bind|  - WorkspacePool (LRU Arc<Workspace>)  |
|  - GET /agents/sessions           |wb  |  - ExplorerSession retained trees      |
|  - GET /agents/sessions/:id/runs  |id  |  - GET/POST /projects/:id/workbench    |
|  - GET /agents/runs/:id/events    |    |  - Single-flight dedupe (never 2xPOST) |
|  - Pending durable submission     |    +----------------------------------------+
+-----------------------------------+                        ^
                                                             |
                                         +-------------------+--------------------+
                                         |           IntentWakeRouter             |
                                         |  NewChat | Typing(400ms) |             |
                                         |  ComputeSurfaceVisible | Submit        |
                                         +----------------------------------------+
```

### Plane 1: Chat Control Plane (`ControlPlane` — Instant & Zero Compute Cost)
- **Zero-handshake construction**: `AgentTarget::control_plane(broker, binding, project_id)`
  derives the exact same `StorageId` (`puppyone-cloud://<api>/<user>/<project>/root/`)
  as an opened Cloud `Workspace` with **zero network calls** and `workbench: None`.
- **Single stable project slot**: `CloudComputerChats` indexes each Cloud
  Computer by `project_id` — never by ephemeral `workbench_id`. When Compute
  Plane later becomes `Live`, `MachinePool::mark_live` updates the existing
  project slot in place with zero tab teardown and zero history reset.
- **Full read & observation without compute**: Listing sessions
  (`/agents/sessions`), loading transcripts (`/agents/sessions/{id}/runs`),
  streaming active runs (`/agents/runs/{id}/events`), stopping runs, approvals,
  visibility changes, and task takeover all run purely over the Control Plane.
- **No full-screen sandbox gate (all ADE entry points unified)**: Switching to
  any saved Cloud Card — whether from the left sidebar, **Homepage**
  (`HomeEvent::OpenCloud`), Header Place menu (`open_item`), Audience actions,
  or Cloud popovers (`Shell::open_cloud_entry`) — immediately dismisses Homepage
  and mounts the real `UnifiedChatConversation` tab over the Control Plane at
  `0ms` (or opens a blank Cloud composer if no saved card exists yet).
  `PendingCard` (`src/app/agent_bench/pending.rs`) is reserved strictly for
  fallback states where no authenticated Cloud Control Plane is available yet.
- **Zero-flash delayed loading & immediate drafting**: On an uncached Control-Plane
  `/runs` fetch, `UnifiedChatConversation` delays revealing `startup_loading` by
  `150ms` (`delayed_loading_reveal_ms`) so fast responses never flash a spinner, and
  keeps the composer interactive (`composer_disabled = snapshot.submitting`) so the
  user can draft immediately while initial history arrives.

### Plane 2: Compute / Sandbox Plane (`ComputeState` — Intent-Based Tiered Wake)
- **Explicit per-machine FSM** inside `MachinePool` (`src/app/agent_bench/machine_pool.rs`):
  `Sleeping → Waking { generation } → Live { workbench_id } | Failed(reason)`.
- **Tiered Intent Wake Matrix (`IntentWakeRouter`)**:

| User Action / Signal | Control Plane | Compute Plane Wake? | UX Contract |
|---|---|---|---|
| Click saved Cloud Card (Right Drawer **closed**) | Instant `Hub` + SWR + `GET /runs` | **No** (`Sleeping`) | `0ms` transcript open, `0` `/workbench` calls, zero billing burn |
| Expand folded Cloud Computer in left sidebar | Instant `Hub` + `GET /sessions` | **No** (`Sleeping`) | Lists all Cloud chats within ~150ms without booting sandbox |
| Click `+` **New Chat** or select Cloud Machine in Place picker | Instant `Hub` | **Yes** (`WakeReason::NewChat`) | Blank composer opens immediately; sandbox warms silently in background |
| Type / paste non-empty text in Cloud Chat composer | Active | **Yes** (`WakeReason::TypingIntent`, debounced `400ms`) | Hides sandbox cold start behind typing latency; empty focus/backspace never wakes |
| Right Drawer **open** on `Files \| Preview \| Screen \| CloudHistory` (on switch or drawer toggle) | Active | **Yes** (`WakeReason::ComputeSurfaceVisible`) | Right drawer shows retained tree or localized `LoadingMark`; main Chat stays unblocked |
| Press **Send** while Compute is `Sleeping` or `Waking` | Optimistic Pending + durable `request_id` | **Yes** (`WakeReason::Submit`) | User message renders immediately; quiet single-line `Waking...` inline status; auto-dispatches `POST /agents/runs` once ready |
| Click Cloud Machine from Homepage / Header in **ADE View** | Instant `Hub` + latest saved card (or blank composer) | **No** if saved card & drawer closed (`Yes` if blank `NewChat` or drawer open) | Dismisses Homepage at `0ms`; never covers ADE Chat with full-window workspace prep |
| Switch to Cloud Machine in **IDE View** (`WorkspaceView::Files`) | Instant `Hub` | **Yes** (Files is primary surface) | Full workspace opens immediately for file editing |

- **Two-tier Single-Flight Wake (`wake_gate.rs` + `BrokerTransport::ensure_workbench`)**:
  1. **In-process single-flight gate (`src/workspace/cloud/wake_gate.rs`)**: shared
     across `opening::attempt`, `opening::wake`, and
     `BrokerTransport::ensure_workbench`, keyed by `(api_url, user, project_id)`.
     If background `IntentWakeRouter` pre-warming and cold `Client::submit`
     race in the exact same millisecond, one thread is elected Leader (RAII
     drop-safe) while followers join on a cancellation-responsive `Condvar` —
     physically guaranteeing at most ONE `POST /projects/{id}/workbench`.
  2. **Protocol-level single-flight**: always begins with `GET /projects/{project}/workbench`.
     - `state == "running"` and `!operation.pending` → returns `workbench_id` immediately.
     - `state == "retained" | "cleanup_pending"` → refuses implicit replacement (`409 workbench_requires_recovery`).
     - Already `starting` or `operation.pending == true` → **never sends a second `POST`**; joins `GET ?wait_seconds=10` polling directly until `running`.
     - Only when truly stopped/absent → sends exactly one `POST /projects/{project}/workbench` and polls until `running`.
  3. **Idle-reclamation & lease-loss self-healing**:
     - `Runtime::prune_lost_cloud_projects()` detects any active or pooled
       workspace with `ws.lost()`, evicts it from `WorkspacePool`, and notifies
       `MachinePool::mark_compute_sleeping()` to reset Compute Plane `Live → Cold`
       and `Hub::detach_workbench()` (preserving the live Control-Plane `Hub`)
       so the next `TypingIntent` immediately pre-warms again.
     - If a cold submission still encounters `workbench_stale`, `Client::submit()`
       detaches the stale ID, runs `ensure_workbench()`, and transparently
       retries the same idempotent `request_id`.

---

## 1.5 Top-Level Outer Shell Isolation (`WindowRoot` → `IdeShell` | `AdeShell`)

**ADE View (`WorkspaceView::Agent`) and IDE View (`WorkspaceView::Files`) are
mutually exclusive top-level outer shells over the same headless runtime
kernels — never one IDE shell patched with scattered `if is_agent_view` flags.**

```text
Shell (Window Composition Root — src/app/mod.rs, <= 800 lines)
 ├── Shared Headless Runtime Kernels (preserved across view switches with 0 interruption)
 │    · AgentCore   (AgentBench, Sessions, AgentBenchLauncher, MachinePool)
 │    · ContextCore (DocumentSession, WorkspacePool, ExplorerSession, EditorArea, SourceControl)
 │    · CloudCore   (WindowCloud, CloudCatalog, CloudScreen, Presence)
 │    · WindowInfra (PaneLayout, PreferencesStore, DialogLayer, Homepage)
 │
 └── Top-Level Outer Shell Switch (src/app/views.rs)
      ├── FileModeShell (single-file window)
      ├── IdeShell (WorkspaceView::Files — views::render_ide_shell)
      │    ├── IdeChrome (chrome/{mod,seam,project_menu,rail}.rs):
      │    │    Header, project_context (Popover::Place / Popover::Project),
      │    │    ProjectSwitcherRail, titlebar_livery, project_actions, HeaderCoachmarks
      │    ├── IdeBody: ExplorerColumn | EditorArea/CloudScreen | FilesRightShell
      │    └── IdeOverlays: IDE opening overlay, editor_body floating notices
      │
      └── AdeShell (WorkspaceView::Agent — views::render_ade_shell)
           ├── AdeChrome (chrome/ade.rs — zero imports/calls to IDE project/rail/coachmark APIs):
           │    Sidebar toggle, drag strip, app update notice, top-right ComputerMark trigger
           ├── AdeBody: AgentSidebarColumn | AgentBench (multi-machine Cards) | ContextDrawer
           └── AdeOverlays: right-drawer CloudScreen stage, drawer-scoped notices (zero IDE chrome)
```

### Hard Isolation Invariants
1. **Dedicated `AdeChrome` boundary (`src/app/chrome/ade.rs`)**:
   - Collapsing the left `AgentSidebar` in ADE View renders ONLY the traffic-light
     drag clearance, optional non-macOS app menu, and the clean sidebar expand
     button (`toggle_sidebar_button`). IDE's `project_context` (`Popover::Place`
     / `Popover::Project` / `"This Mac"` / `"This project"` menu) and IDE
     `titlebar_livery` are structurally absent from `AdeChrome` in both
     `hidden_header = true` and `hidden_header = false`.
   - The app update notice belongs to the window, immediately before the
     Computer trigger. Only the top-right pane supplies it when AgentBench owns
     Row 1. It remains available when the drawer opens. The detail card observes
     the shared update service; restarting uses the ordinary quit barriers.
2. **Zero IDE Rail Width in ADE View**:
   - `WindowChrome::rail_shown_for(view)` / `rail_width_for(view)` and
     `Shell::active_rail_width(cx)` always return `false` / `0.0` outside IDE
     View (`WorkspaceView::Files`), so `project_switcher_rail = true` never
     paints an IDE rail or steals pane width in ADE View.
3. **Zero IDE Overlays in Active ADE Workspace**:
   - `HeaderCoachmarks` (mounted only in `render_ide_shell` and additionally
     guarded in `HeaderCoachmarks::shown()` on `WorkspaceView::Files`) never
     appears in ADE View.
   - `ProjectActions` is mounted only inside `IdeShell` or while `Homepage`
     (`home == true`) is displayed — never inside an active ADE workspace.
   - File/preview notices in ADE View anchor strictly to the right
     `ContextDrawer` (`end_drawer_body`) when the drawer is open, never over the
     main Chat canvas.
4. **Clean View-Switch State Hygiene**:
   - `Shell::apply_workspace_view` synchronously dismisses transient popovers,
     explorer context menus, and `ProjectActions`.
   - `Shell::set_popover` and `Command::ProjectMenu` / `Command::LocationMenu`
     reject IDE-only `Popover::Project` / `Popover::Place` whenever active in
     ADE View.

---

## 1.6 Single-Launcher, Explicit Session Ownership & Runtime-Locked Chat Lifecycle

In multi-card **ADE View** (where every `This Mac` card without a folder shares
the same `(owner_id, workspace_root = $HOME)` and runs heterogeneous runtimes
such as Claude Code, Codex, OpenCode, Pi, and Built-in side-by-side), legacy
IDE single-chat assumptions (*"one workspace has one live chat; retry calls
`resume_session(session_id: None)` to adopt whatever is running; fallback to an
in-panel `'Start with an Agent'` chooser"*) are **strictly prohibited**.

```text
+======================================================================================+
|  Layer 4: Top-Level Perspective Shell (stateless projections, strictly exclusive)     |
|    IdeShell (Files-first + IdeChrome)      |      AdeShell (Agent-first + AdeChrome)  |
+============================================+=========================================+
                                             |
                                             v
+======================================================================================+
|  Layer 3: Window Orchestration & Single Entry Point                                   |
|    Shell + ActiveContext + Sessions (1:1 Card <-> (machine, thread_id) ownership)    |
|    + AgentBench (multi-card / split-pane host)                                        |
|    + Single Entry Launcher: AgentBenchLauncher (select Computer + Agent + Model)      |
+============================================+=========================================+
                                             |
                                             v
+======================================================================================+
|  Layer 2: Unified Chat Session Core (features/chat_session — SINGLE UI & TAB)        |
|    UnifiedChatItem (ONE AgentBenchItem for Local / Remote / Cloud Hosted / BYO)      |
|      └── UnifiedChatConversation (ONE GPUI View over ChatSessionShell)               |
|            · ChatSessionShell (TranscriptView.cached() + ComposerView + StatusCard   |
|              + TaskBar + DocksView + ReadOnlyTaskDock; ZERO legacy panel/launcher)   |
|            · ONE path — UnifiedSessionController over Arc<dyn AgentSessionPort>:     |
|                ├── LocalHostSessionPort   (this computer: po-agent engine;           |
|                │     SessionBindingMode, tab lease, ModelConnections, Seeded)        |
|                ├── RemoteAgentSessionPort (Other Computer over russh Channel 1)      |
|                └── CloudComputerSessionPort (Cloud Computer Host: Channel 1 relay)   |
+========================+======================================+======================+
                         | Channel 1: Session / Run Lifecycle   | Channel 2: Workspace
          +--------------+-------------------+------------------+
          |                                  |                  |
          v                                  v                  v
+--------------------+           +---------------------+   +---------------------------+
| Local AgentService |           | Remote Host Daemon  |   | Cloud Control + Compute   |
| (po-agent in-proc) |           | (russh subsystem)   |   | (HTTPS + SSE + Sandbox)   |
| · Runtime-isolated |           | · Same Channel 1    |   | · Control Plane @ 0ms     |
|   find_owned /     |           |   protocol          |   | · Tiered Intent Wake      |
|   take_retired /   |           | · Granted folder    |   | · cloud-pi & Personal BYO |
|   discard_retired  |           |   isolation         |   |                           |
+--------------------+           +---------------------+   +---------------------------+
```

### Hard Invariants for Local & Multi-Card Chat Sessions

1. **Strict Backend Runtime & Tab-Lease Isolation (`po-agent`)**:
   - `AgentSessionStore::find_owned`, `take_retired`, and `discard_retired`
     (`src/agent/application/agent_session_store.rs`) accept
     `runtime_id: Option<&str>` and `lease_owner: Option<&str>` (`itemId` /
     `controllerId`) and **never** return or discard a session belonging to a
     different runtime or leased by another live tab.
   - `AgentSessionLifecycle::resume_session`
     (`src/agent/application/session/agent_session_lifecycle.rs`) validates both
     `requested_runtime` and `lease_owner` before consulting live (`find_owned`),
     retired (`take_retired`), or persisted (`cache`) records — eliminating both
     cross-runtime hijacking AND same-runtime multi-tab hijacking in `$HOME`.
   - `AgentControllerRegistry` injects each tab's unique `item_id` into
     `AgentSessionController::new_for_item`, which forwards `itemId` on
     `CreateSession`, `ResumeSession`, and `OpenSession`.
   - Creating a new session on `runtime_id` only discards retired sessions of
     that same `runtime_id`, never evicting another runtime's retired session.
2. **Explicit `SessionBindingMode` & Deterministic Retry (`AgentSessionController`)**:
   - Every workbench-created tab binds explicitly at construction time:
     - `BoundNew { runtime_id }` (`begin_initialize_for_runtime`,
       `initialize_for_runtime`, `select_runtime`): retries/refreshes re-inspect
       `runtime_id` with `restore_latest = false` and prepare a fresh session —
       **never** calling `resume_session(session_id: None)` to steal another
       card's session. Once its own `session.id` is created, it upgrades in place
       to `BoundSaved { session_id, runtime_id }`.
     - `BoundSaved { session_id, runtime_id }` (`open_saved_session`): retries
       and reconnects reopen **only** that exact `(session_id, runtime_id)`.
   - `apply_snapshot_state` rejects any snapshot whose `runtime_id` contradicts
     an active `BoundNew`/`BoundSaved` binding and keeps
     `inspection.selected_runtime_id` + `inspection.runtimes` consistent with the
     bound runtime so a scoped single-runtime inspection can never contradict the
     active session.
3. **Single Chat UI & Single Launcher Contract (Zero Retired Duplicate Stacks)**:
   - `AgentBenchLauncher` is the sole user-facing Agent/Computer selector in
     both ADE View and IDE View.
   - `UnifiedChatConversation` + `UnifiedChatItem` (`src/features/chat_session/`)
     are the sole chat view and workbench tab across Local, Remote Host, Cloud
     Hosted, and Cloud Personal BYO (including IDE View & HTML File Mode via
     `AgentCore::ensure_active_chat` -> `Entity<UnifiedChatConversation>`).
   - Legacy `features/desktop_agent/ui/panel/` (including `launcher.rs`
     `"Start with an Agent"`), `features/desktop_agent/workbench/item.rs`, and
     `features/cloud/agent/{conversation.rs, item.rs, attachments.rs}` are
     **permanently retired** and guarded against reintroduction by
     `tools/check-ui-boundaries.py`.
   - `AgentChatViewModel::show_runtime_launcher` is unconditionally `false`.
4. **1:1 Card-to-Thread Ownership (`Sessions`)**:
   - `Sessions` enforces that no two cards on the same `Machine` claim the same
     persisted `thread_id`, both during live tab synchronization (`sync`) and
     during persistence load (`Library::deduplicate_threads`), self-healing any
     previously corrupted duplicate local cards without data loss.

---

## 2. Atomic Context Switching (`ActiveContext` — Single Source of Truth)

Left sidebar (`AgentSidebar`), Main canvas (`AgentBench`), and Right drawer
(`ContextDrawer` / `FilesBrowser` / `EditorArea`) are **three simultaneous views
of one atomic user intent**. Split-brain frames — where the left sidebar snaps
back to an older thread, the main canvas spawns a ghost blank conversation, or
the right sidebar remains frozen on the previous machine's folder — are
structural bugs prohibited by the invariants below.

### Data Model (`src/app/active_context.rs`)

```rust
pub struct ActiveContext {
    pub generation: u64,               // Monotonic navigation epoch; rejects late completions
    pub machine: MachineId,            // Local | Cloud(project_id)
    pub workspace: WorkspaceTarget,    // Local(PathBuf) | Cloud(project_id)
    pub card: Option<String>,          // Active ADE sidebar card (if any)
    pub intent: ContextIntent,         // ShowCard | NewDraft | BrowseFiles
}
```

### Unidirectional Invariants

1. **Frame-0 Authority**: Clicking a card or machine synchronously increments
   `ActiveContext.generation` and updates `machine`, `workspace`, `card`, and
   `intent` on the exact same tick before any async I/O starts.
2. **Stale-Completion Fencing**: Every async open, reconnect, or history load
   carries or validates against the active target/generation. If the user clicks
   `Machine A → Machine B → Machine C`, late responses from `B` populate
   background warm pools/caches only and **never** overwrite `Sessions.shown`,
   steal focus, or swap the visible right sidebar.
3. **Strict Separation of `NewDraft` vs `ShowCard`**:
   - A blank composer (`Content::Launcher`) is shown **only** when the user
     explicitly triggers `+` New Chat (`ContextIntent::NewDraft`).
   - Switching cards suppresses `ClosedLastTab → ensure_open_tab` while closing
     an abandoned untouched draft on the previous card so no ghost empty tab is
     ever created mid-transition.
   - Selecting a saved card on a signed-in Cloud Machine immediately mounts its
     real `UnifiedChatConversation` over the Control Plane without waiting for
     Compute; `Sessions.shown` stays locked on that card across every refresh.

---

## 3. Symmetric Multi-Machine Runtime Pools (`MachinePool` ↔ `WorkspacePool`)

Both cores keep multiple Cloud Machines hot simultaneously with zero teardown on
switch:

### `MachinePool` (`src/app/agent_bench/machine_pool.rs`)
- **Chat Plane (`CloudComputerChats`)**: Instant per-project registration and
  `CloudComputerSessionPort` (built-in Agent + CLIs over Cloud Computer Host
  SSH Channel 1).
- **Compute Plane (`ComputeState`)**: Independent per-project sandbox FSM
  (`Sleeping → Waking { generation } → Live { workbench_id } | Failed(reason)`).
  Attaching a live `workbench_id` updates the project slot in place.

### `WorkspacePool` (`src/documents/workspace_pool.rs`)
- Bounded LRU pool (capacity 6) of live, authorized Cloud `Arc<Workspace>`
  instances keyed by `(authority_key, project_id)` inside `Documents`.
- **Warm Hit (`0ms`)**: Returning to a previously opened Cloud Machine hits
  `WorkspacePool` synchronously, skips `opening::prepare`, adopts the warm
  `Arc<Workspace>` immediately, and triggers a silent background root listing
  revalidation.
- **Authority & Lease Safety**:
  - Account sign-out or session/binding change clears every entry in both
    `MachinePool` and `WorkspacePool` immediately.
  - Any invalidated lease (`ErrorKind::Invalidated` / stale workbench) evicts
    that project from `WorkspacePool` and resets its `ComputeState` to
    `Sleeping` so the next compute intent cleanly re-wakes.
- **In-Flight Promotion**: If a background compute pre-warm (`prewarm_cloud`) is
  already running when the user opens a compute surface (`Files`/`Screen`) or
  submits a prompt, `open_cloud` promotes the in-flight preparation rather than
  cancelling and restarting network handshakes from zero.

---

## 4. Deterministic Cloud Session Reopening & Dual SWR Caches

### Deterministic Reopen by `session_id`
`Hub::new_with_user` begins with an empty `history` until its asynchronous
`GET /sessions` completes. Reopening a retained Cloud conversation
(`RetainedItem::Chat { thread: Some(session_id), .. }`) **must never** fall
back to `session = None` (which would create a brand-new blank conversation).
Instead, `Launcher::reopen` passes a deterministic `Session` seed built from the
known `thread_id` (and known title / shared flag) straight to
`CloudAgentController`, which immediately issues `GET /sessions/{id}/runs`.

### Dual Stale-While-Revalidate (SWR) Caches
1. **Cloud Transcript SWR Cache (`src/features/cloud/agent/transcript_cache.rs`)**:
   - Bounded in-memory LRU (`MAX_MEMORY_SESSIONS = 64`) + atomic on-disk cache
     keyed by `(hub.storage, session_id)` storing the latest projected `Vec<Run>`.
   - On reopen, `CloudAgentController` hydrates `runs` synchronously from cache
     at `0ms` so the transcript paints immediately while `Core::load()`
     revalidates in the background without blanking or flashing an empty state.
2. **Explorer Tree SWR Cache (`ExplorerSession::retained`)**:
   - `ExplorerSession` indexes retained per-workspace trees by both Cloud
     `project_id` and local root path.
   - At frame 0 of a machine switch, `Shell` notifies `ExplorerSession` and
     `RightSidebar`:
     - **Warm cache hit**: `ExplorerSession` immediately swaps its visible tree
       to the cached snapshot (`0ms`), updates `FilesBrowser` to the target
       machine, and revalidates silently once compute is live.
     - **Cold miss**: `ExplorerSession` enters an explicit switching target
       state, `ContextDrawer` automatically exits any previous-machine file
       `Preview` back to `Surface::Files`, and `FilesBrowser` renders PuppyOne's
       canonical centered `LoadingMark::area()` (only inside the right drawer —
       never leaving the previous machine's files on screen and never blocking
       the main Chat canvas).

---

## 5. Boundary Rules & Enforcement

All changes under `src/app/`, `src/documents/`, and `src/features/` must satisfy
`tools/check-ui-boundaries.py`:
- `src/app/mod.rs` remains ≤ 800 lines; `impl Shell` lives only in `mod.rs` and
  `command/{route,events,pump}.rs`.
- `render()` methods are strictly read-only (no `.update()`, `.emit()`,
  `sync_*()`, `guard_*()`, or `persist()`).
- `src/features/agent_bench/` remains contribution-neutral (never imports
  `features::cloud` or `features::desktop_agent`; pending-card UI is rendered
  through the `AgentBenchHost` trait, and compute-intent signals pass only a
  neutral `root: PathBuf`).
- `tools/check-ui-boundaries.py` enforces the unidirectional Chat & Host architecture:
  - Retired chat UI modules (`features/cloud/agent/{conversation.rs, item.rs, attachments.rs}`,
    `features/desktop_agent/ui/` entire directory, `features/desktop_agent/infrastructure/compute.rs`,
    `features/desktop_agent/workbench/item.rs`) and retired duplicate types
    (`CloudAgentConversation`, `CloudAgentItem`, `AgentChatTabPanel`, `AgentChatItem`)
    cannot be reintroduced.
  - `src/features/cloud/` must never import `features::desktop_agent` (shared UI,
    history source, view-model, and pickers come exclusively from `features::chat_session`).
  - `src/features/chat_session/ui/` and `src/features/desktop_agent/` must never
    import `features::cloud` or `workspace::cloud::agent`.
  - `src/features/chat_session/domain/` stays 100% pure Rust (zero `gpui::`, zero OS I/O),
    and `src/features/chat_session/ui/` sees `agent::contract` only.
- `src/documents/` and `src/app/explorer/` never touch `std::fs` or
  `workspace::local` directly — all storage flows through `Workspace` ports.
- No colour literals outside `theme.rs`; all chrome and status surfaces derive
  from `cx.palette()` via `theme::alpha` / `theme::mix`.
- **Chat Transcript High-FPS Scroll & Cache Guardrails** (full architecture in
  `src/features/chat_session/README.md`):
  - `TranscriptView` isolates `TranscriptListView` inside `.cached(fill())` and
    mounts scroll-reactive chrome (`JumpLatestOverlay` hosting `TopFade`,
    fading `Scrollbar`, and the "Jump to latest" pill) as an uncached sibling so
    composer typing, dock updates, and 900ms scrollbar fade animations execute
    `0` `render_row` calls.
  - The view owning `list()` (`TranscriptListView`) must never read scroll
    offsets in `render()`, never wrap `list()` inside `with_bounds::prepaint`,
    and never call `weak.update()` / `cx.notify()` on routine wheel ticks or
    inside `list`'s row closure (render rows via non-entity
    `Rc<RefCell<TranscriptModel>>`).
  - Expensive Markdown and text layout work (AST, flattened inline runs, GFM
    table column `shape_line` metrics, highlighted code `TextRun`s, and
    `RichText` `TextLayout` via `StyledText::with_layout`) lives behind bounded
    LRU caches so 120Hz scrolling avoids repeat shaping and font resolution.
