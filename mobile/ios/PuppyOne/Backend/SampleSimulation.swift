import notify
import Foundation

/// Scripted chat simulator used exclusively by `SampleBackend`.
extension SampleBackend {
    func sendMessage(handle: SampleChatHandle, text: String, attachments: [String]) {
        guard let c = computer(handle.computerId) else { return }
        var turn = Turn(u: text)
        turn.attachments = attachments
        if handle.turns.isEmpty || handle.title == "New chat" { handle.title = String(text.prefix(28)) }
        if c.status == .offline {
            turn.queued = true
            turn.waitingForComputer = true
            turn.startedAt = nil
            handle.turns.append(turn)
            handle.state = .queued
            return
        }
        handle.turns.append(turn)
        handle.state = .working
        handle.timeLabel = "Now"
        handle.error = nil
        let script = genericScript(handle: handle, text: text)
        // `-PuppyOneSampleNoHost`: the computer wakes but has no Host, as computers set up before Agents do.
        let noServer = ProcessInfo.processInfo.arguments.contains("-PuppyOneSampleNoHost")
        if c.status == .asleep || c.status == .waking || noServer {
            if c.status == .asleep { wake(computerId: c.id) }
            // Subscribe before exposing the first state, so even a fast test
            // cannot acknowledge it before the sample is listening.
            let steps = noServer ? sampleChatSteps() : nil
            handle.reaching = .waking
            Task {
                var iterator = steps?.makeAsyncIterator()
                if steps != nil {
                    guard await iterator?.next() != nil else { return }
                } else {
                    try? await Task.sleep(for: .seconds(4))
                }
                guard handle.state == .working, handle.turns.last?.id == turn.id else { return }
                handle.reaching = .connecting
                self.sink?.backendDidChangeChat(handle.id, immediate: true)
                if steps != nil {
                    guard await iterator?.next() != nil else { return }
                } else {
                    try? await Task.sleep(for: .seconds(2))
                }
                guard handle.state == .working, let last = handle.turns.indices.last,
                      handle.turns[last].id == turn.id else { return }
                handle.reaching = nil
                if noServer {
                    // The sample never handed this request to a Host. Only this row can be retried.
                    handle.turns[last].delivery = .refused
                    handle.turns[last].retryId = turn.id
                    handle.error = "This cloud computer was set up before Agents could run on it. Get a new cloud computer to use Agents there."
                    handle.state = .done
                    self.sink?.backendDidChangeChat(handle.id, immediate: true)
                } else {
                    self.run(handle.id, script)
                }
            }
        } else {
            run(handle.id, script)
        }
    }

    /// XCTest and the sample app run in different processes. A notification
    /// carries no data and is scoped to a single launch by the test's UUID.
    private func sampleChatSteps() -> AsyncStream<Void>? {
        #if DEBUG
        if let channel = ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_CHAT_STEP"] {
            return AsyncStream(bufferingPolicy: .bufferingNewest(1)) { continuation in
                var token: Int32 = 0
                let status = notify_register_dispatch(channel, &token, .main) { _ in
                    continuation.yield(())
                }
                guard status == NOTIFY_STATUS_OK else {
                    continuation.finish()
                    return
                }
                let registration = token
                continuation.onTermination = { _ in _ = notify_cancel(registration) }
                // End an abandoned test without advancing an unobserved phase.
                Task {
                    try? await Task.sleep(for: .seconds(90))
                    continuation.finish()
                }
            }
        }
        #endif
        return nil
    }

    func stopChat(handle: SampleChatHandle) {
        guard handle.state == .working, var t = handle.turns.last else { return }
        for s in t.steps.indices where t.steps[s].live == true {
            t.steps[s].live = false
            t.steps[s].m = "stopped"
        }
        t.a.append(Block(t: "note", text: "Stopped."))
        t.worked = elapsed(t)
        handle.turns[handle.turns.count - 1] = t
        handle.reaching = nil
        handle.state = .done
        handle.timeLabel = nowLabel
        running.remove(handle.id)
    }

    func approveChat(handle: SampleChatHandle, decision: Decision) {
        guard handle.state == .approval, let ask = handle.turns.last?.ask else { return }
        handle.turns[handle.turns.count - 1].ask = nil
        if decision == .always { handle.alwaysAllow = true }
        if decision == .deny {
            handle.turns[handle.turns.count - 1].a.append(
                Block(t: "p", text: "好，没推。分支还在 `fix/windows-build`，想推的时候再叫我。")
            )
            handle.state = .done
            handle.timeLabel = nowLabel
            return
        }
        handle.state = .working
        run(handle.id, [
            .step(Step(k: .run, v: "Ran", o: ask.cmd, out: "To github.com:puppyone/puppyone.git\n * [new branch]      fix/windows-build -> fix/windows-build"), 2.4),
            .think(1.2),
            .answer([Block(t: "p", text: "推上去了：`fix/windows-build` 已经在 GitHub 上，别人现在能看到这个分支。")]),
        ])
    }

    func startSampleWork() {
        // A UI test can hold its recipient until it explicitly submits to it.
        if ProcessInfo.processInfo.environment["PUPPYONE_HOLD_SAMPLE_WORK"] == "1" { return }
        for h in handles.values where h.state == .working && !h.turns.isEmpty {
            let n = h.turns.count - 1
            let total = h.turns[n].total ?? 60
            h.turns[n].startedAt = Date.now.addingTimeInterval(-total)
            let id = h.id
            sink?.backendDidChangeChat(id, immediate: true)
            running.insert(id)
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(14))
                guard running.contains(id), let h = self.handles[id], h.state == .working, !h.turns.isEmpty else { return }
                let n = h.turns.count - 1
                if let s = h.turns[n].steps.lastIndex(where: { $0.live == true }) {
                    h.turns[n].steps[s].live = false
                    h.turns[n].steps[s].v = "Ran"
                    h.turns[n].steps[s].m = "\(Int(self.elapsed(h.turns[n]) - 24)) s"
                    h.turns[n].steps[s].out = "vite v6.0.3 building for production…\n✓ 38 modules transformed.\ndist/index.html   1.2 kB\n✓ built in 2.1 s"
                    self.sink?.backendDidChangeChat(id, immediate: true)
                }
                self.run(id, [
                    .think(3),
                    .answer([Block(t: "p", text: "网页做好了：`健身/我的健身.html` 现在按周画出训练量，最近 8 周从 **40 kg** 涨到 **82 kg**。打开 Files 里的这个文件就能看。")]),
                ])
            }
        }
    }

    private func run(_ chatId: String, _ script: [Sim]) {
        running.insert(chatId)
        Task { @MainActor in
            for ev in script {
                guard running.contains(chatId), let h = handles[chatId], !h.turns.isEmpty else { return }
                let n = h.turns.count - 1
                let t0 = elapsed(h.turns[n])
                switch ev {
                case .think(let s):
                    try? await Task.sleep(for: .seconds(s))
                    appendSpan(chatId, Span(kind: "think", start: t0, end: t0 + s, label: "Thinking"))
                case .step(var st, let s):
                    st.live = true
                    if st.v == "Ran" { st.v = "Running" }
                    h.turns[n].steps.append(st)
                    let at = h.turns[n].steps.count - 1
                    sink?.backendDidChangeChat(chatId, immediate: true)
                    try? await Task.sleep(for: .seconds(s))
                    guard running.contains(chatId), let h2 = handles[chatId], n < h2.turns.count else { return }
                    h2.turns[n].steps[at].live = false
                    if h2.turns[n].steps[at].v == "Running" { h2.turns[n].steps[at].v = "Ran" }
                    if h2.turns[n].steps[at].m == nil { h2.turns[n].steps[at].m = fmtSeconds((s * 10).rounded() / 10) }
                    appendSpan(chatId, Span(kind: st.k.rawValue, start: t0, end: t0 + s, label: "\(st.v) \(st.o)"))
                    sink?.backendDidChangeChat(chatId, immediate: true)
                case .answer(let blocks):
                    h.turns[n].a += blocks
                    sink?.backendDidChangeChat(chatId, immediate: true)
                case .ask(let ask):
                    if h.alwaysAllow { continue }
                    h.turns[n].ask = ask
                    h.state = .approval
                    running.remove(chatId)
                    sink?.backendDidChangeChat(chatId, immediate: true)
                    return
                }
            }
            guard let h = handles[chatId], !h.turns.isEmpty else { return }
            let n = h.turns.count - 1
            h.turns[n].worked = (elapsed(h.turns[n]) * 10).rounded() / 10
            h.turns[n].live = nil
            h.state = .done
            h.timeLabel = nowLabel
            running.remove(chatId)
            sink?.backendDidChangeChat(chatId, immediate: true)
        }
    }

    private func genericScript(handle: SampleChatHandle, text: String) -> [Sim] {
        let c = computer(handle.computerId)
        let folder = handle.folder.flatMap { fileNode(computerId: handle.computerId, path: $0.split(separator: "/").map(String.init)) }
        let kids = folder?.kids ?? rootFolders(computerId: handle.computerId)
        let files = kids.filter { !$0.isFolder }.count, dirs = kids.filter(\.isFolder).count
        let listing = kids.map { $0.isFolder ? "\($0.n)/" : $0.n }.joined(separator: "\n")
        return [
            .think(1.4),
            .step(Step(k: .explore, v: "Listed", o: "/" + (handle.folder ?? "~")), 0.5),
            .step(Step(k: .run, v: "Ran", o: "ls", out: listing.isEmpty ? "(empty)" : listing), 0.9),
            .think(1.2),
            .answer([
                Block(t: "p", text: "收到：「\(text)」"),
                Block(t: "p", text: "我在 **\(c?.name ?? "")** 的 `\(handle.folderName)` 里看了一下：\(files) 个文件、\(dirs) 个文件夹。接下来从哪个开始？"),
            ]),
        ]
    }

    private func appendSpan(_ chatId: String, _ span: Span) {
        guard let h = handles[chatId], !h.turns.isEmpty else { return }
        h.turns[h.turns.count - 1].tl.append(span)
    }

    private func elapsed(_ t: Turn) -> Double { t.startedAt.map { Date.now.timeIntervalSince($0) } ?? (t.worked ?? 0) }
}

@MainActor
final class SampleChatHandle: ChatSubmissionRetry {
    let id: String
    let computerId: String
    var folder: String?
    var title: String
    var timeLabel: String
    var state: ChatState
    var turns: [Turn]
    var alwaysAllow: Bool
    var reaching: Reaching?
    var error: String?
    private weak var backend: SampleBackend?

    var folderName: String { folder.map { String($0.split(separator: "/").last ?? "") } ?? "Home folder" }

    init(chat: ChatModel, backend: SampleBackend) {
        self.id = chat.id
        self.computerId = chat.c
        self.folder = chat.f
        self.title = chat.t
        self.timeLabel = chat.tm
        self.state = chat.st
        self.turns = chat.turns
        self.alwaysAllow = chat.alwaysAllow
        self.backend = backend
    }

    func syncFromModel(_ chat: ChatModel) {
        title = chat.t
        timeLabel = chat.tm
        state = chat.st
        turns = chat.turns
        alwaysAllow = chat.alwaysAllow
    }

    func snapshot() async -> ChatSnapshot {
        ChatSnapshot(
            turns: turns, state: state, sessionId: nil, title: title, timeLabel: timeLabel,
            approvalId: state == .approval ? "sample-approval-\(id)" : nil, readOnly: false, error: error,
            reaching: reaching, activityRowId: turns.last?.id
        )
    }

    func send(text: String, attachments: [String]) throws {
        backend?.sendMessage(handle: self, text: text, attachments: attachments)
    }

    func retryRefused(requestId: String) throws {
        guard let backend, backend.computer(computerId) != nil, state == .done,
              let failed = turns.last, failed.delivery == .refused,
              failed.retryId == requestId, failed.id == requestId else { return }
        // Consume this attempt before creating its replacement with the original content.
        turns.removeLast()
        error = nil
        backend.sendMessage(handle: self, text: failed.u, attachments: failed.attachments)
    }

    func stop() { backend?.stopChat(handle: self) }
    func approve(requestId: String, decision: Decision) { backend?.approveChat(handle: self, decision: decision) }
    func leave() {}
}

#if DEBUG
extension SampleBackend {
    /// Deliberately list a named project before the host's default bucket.
    func sampleProjects(_ computer: String) -> PersonalHistoryPage {
        let projects = [
            PersonalChatProject(id: "ios", name: "PuppyOne iOS", sessions: ["preview", "tabs"]),
            PersonalChatProject(id: "home", name: "", sessions: ["steam", "running"]),
            PersonalChatProject(id: "web", name: "Website", sessions: ["pricing"])
        ]
        func row(_ id: String, _ title: String, _ agent: String) -> SessionInfo {
            SessionInfo(id: id, computerId: computer, title: title, agentId: agent, ownerName: nil,
                        updatedAt: "2026-12-17T00:00:00Z", shared: false, activity: nil)
        }
        return PersonalHistoryPage(projects: projects, historyOnly: [], rows: [
            row("running", "查看正在运行的应用", "codex"),
            row("steam", "Open Steam Store", "antigravity"),
            row("tabs", "Keep chat drafts across tabs", "codex"),
            row("preview", "优化 Markdown 文件预览", "codex"),
            row("pricing", "Update the pricing page", "antigravity")
        ], complete: true)
    }
}
#endif
