# Window Dual-Core & Multi-Machine Context Architecture (`src/app/`)

`Shell` (`src/app/mod.rs`) is the lean composition root of a PuppyOne window. Both
perspectives — **IDE View** (`WorkspaceView::Files`) and **ADE View**
(`WorkspaceView::Agent`) — run over the exact same **symmetric Dual-Core
runtime** (`AgentCore` ↔ `ContextCore`) and the same **Atomic Multi-Machine
Navigation Contract**. IDE View is simply a single-machine projection over the
same pools and invariants.

```text
Layer 4: Outer Perspectives & Views (stateless projections — never mutate in render)
         AgentSidebar / ContextDrawer / FilesBrowser / FilesRightShell / WindowChrome
─────────────────────────────────────────────────────────────────────────────────────
Layer 3: Window Orchestration & Atomic Navigation (Single Source of Truth)
         Shell + ActiveContext (generation-fenced) + Sessions + command/{route,events,pump}.rs
─────────────────────────────────────────────────────────────────────────────────────
Layer 2: Symmetric Dual Cores (multi-machine hot pools, zero teardown on switch)
         ├── AgentCore    : AgentBench + MachinePool (Hubs + watchers) + TranscriptCache (SWR)
         └── ContextCore  : Documents + WorkspacePool (LRU Arc<Workspace>) + ExplorerSession
                            (retained SWR trees) + EditorArea + ContextTools
─────────────────────────────────────────────────────────────────────────────────────
Layer 1: Foundation Crates (compiler-enforced downward dependencies)
         po-contracts ← po-platform ← po-workspace ← po-agent; po-ui; po-file-bench
```

---

## 1. Atomic Context Switching (`ActiveContext` — Single Source of Truth)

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
   - Selecting a sleeping card on a cold Cloud Machine keeps `Sessions.shown`
     locked on that card (`Sessions::refresh` never overwrites `shown` while a
     pending card switch is in flight) and renders a dedicated **Pending Card
     surface** (real card title + target machine identity + quiet message
     skeleton, or inline error + Retry on failure) — never an empty void or a
     blank new-chat composer.

---

## 2. Symmetric Multi-Machine Runtime Pools (`MachinePool` ↔ `WorkspacePool`)

Historically, `AgentCore` gained `MachinePool` (hot multi-machine Hubs) while
`ContextCore` remained a single-slot IDE model (`Documents.workspace`), forcing
every `Cloud A → Cloud B → Cloud A` switch to rerun the full network
`opening::prepare` pipeline (`repository-context` → `workbench/open` → root
`list`). Both cores are now symmetric:

### `MachinePool` (`src/app/agent_bench/machine_pool.rs`)
- Tracks per-Cloud-Machine connection FSM:
  `Cold → Connecting { generation } → Live | Failed(reason)`.
- Keeps multiple Cloud `Hub`s and `watch_history` subscriptions hot
  simultaneously in one window (`A ↔ B ↔ This Mac` = `0ms` Hub reuse).

### `WorkspacePool` (`src/documents/workspace_pool.rs`)
- Bounded LRU pool (capacity 6) of live, authorized Cloud `Arc<Workspace>`
  instances keyed by `(authority_key, project_id)` inside `Documents`.
- **Warm Hit (`0ms`)**: Returning to a previously opened Cloud Machine hits
  `WorkspacePool` synchronously, skips `opening::prepare`, adopts the warm
  `Arc<Workspace>` immediately, and triggers a silent background root listing
  revalidation.
- **Authority & Lease Safety**:
  - Account sign-out or session/binding change clears every entry immediately.
  - Any invalidated lease (`ErrorKind::Invalidated` / stale workbench) evicts
    that project from `WorkspacePool` so the next open cleanly re-prepares.
- **In-Flight Promotion**: If a speculative pre-warm for `project_id` is already
  running when the user activates `project_id`, `open_cloud` promotes the
  in-flight preparation rather than cancelling and restarting network handshakes
  from zero.

---

## 3. Deterministic Cloud Session Reopening & Dual SWR Caches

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
   - Bounded in-memory + atomic on-disk cache keyed by `(hub.storage, session_id)`
     storing the latest projected `Vec<Run>`.
   - On reopen, `CloudAgentController` hydrates `runs` synchronously from cache
     at `0ms` so the transcript paints immediately while `Core::load()`
     revalidates in the background without blanking or flashing an empty state.
2. **Explorer Tree SWR Cache (`ExplorerSession::retained`)**:
   - `ExplorerSession` indexes retained per-workspace trees by both Cloud
     `project_id` and local root path.
   - At frame 0 of a machine switch, `Shell` notifies `ExplorerSession` and
     `RightSidebar`:
     - **Warm cache hit**: `ExplorerSession` immediately swaps its visible tree
       to the cached snapshot (`0ms`), updates `FilesBrowser`'s bottom Path Bar
       to the target machine, and revalidates silently once the workspace
       completes.
     - **Cold miss**: `ExplorerSession` enters an explicit switching target
       state, `ContextDrawer` automatically exits any previous-machine file
       `Preview` back to `Surface::Files`, and `FilesBrowser` immediately renders
       the target machine's toolbar title, `[MachineMark] MachineName` bottom
       path bar, and view-matched skeleton (`Icons` tiles / `List` rows /
       `Outline` loading) — never leaving the previous machine's files on screen.

---

## 4. Speculative Background Pre-warming

Expanding a folded Cloud Computer heading in `AgentSidebar` emits
`AgentSidebarEvent::PrewarmCloudMachine(project_id)` when that machine is still
`Cold`:
- `Documents::prewarm_cloud` prepares the workspace on `IoLane::Background`
  without cancelling or touching the currently active workspace or `ActiveContext`.
- On completion (`pumped.prewarmed`), `Shell` silently seeds:
  1. `WorkspacePool` with the live `Arc<Workspace>`,
  2. `ExplorerSession.retained` with its initial root `Vec<Node>`, and
  3. `MachinePool` with its `AgentTarget` (bringing the `Hub` + history watcher
     `Live`).
- Because `ActiveContext` is untouched, the current conversation and right
  sidebar do not flicker; when the user clicks a conversation inside the
  expanded machine moments later, both Chat and Files switch in `0ms`.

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
  through the `AgentBenchHost` trait).
- `src/documents/` and `src/app/explorer/` never touch `std::fs` or
  `workspace::local` directly — all storage flows through `Workspace` ports.
- No colour literals outside `theme.rs`; all skeleton & chrome colours derive
  from `cx.palette()` via `theme::alpha` / `theme::mix`.
