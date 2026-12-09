import Foundation
import Observation

/// Offline preview & screenshot backend powered by bundled `sample-data.json` and a small script simulator.
@MainActor @Observable
final class SampleBackend: Backend {
    let capabilities: Capabilities
    let filesPresentation: FilesPresentation = .local
    let screenPresentation: ScreenPresentation = .simulated
    let agentCatalogMode: AgentCatalogMode = .staticList
    let syncsRemoteHistory = false

    let startError: String? = nil
    let initialLoadState: LoadState = .ready
    let initialSignedIn = true
    let initialAccount: AccountInfo? = nil
    let initialUser: UserInfo
    let initialPlan: PlanInfo?
    let initialComputers: [Computer]
    let initialChats: [ChatModel]
    let shapes: [String: ShapeInfo]
    let shapeOrder: [String]
    let quietColors: [String]

    // Observable sample-only state accessed through AppStore forwarding methods.
    var fs: [String: [FileNode]]
    var commits: [String: [Commit]]
    var changes: [String: [FileChange]]
    var diffs: [String: [DiffLine]]
    var bodies: [String: FileBody]
    var createProgress: [String: Double] = [:]
    var terminal: [String: [String]] = [:]

    @ObservationIgnored private var computers: [Computer]
    @ObservationIgnored private var handles: [String: SampleChatHandle] = [:]
    @ObservationIgnored private var running: Set<String> = []
    @ObservationIgnored private var counter = 0
    @ObservationIgnored private weak var sink: (any BackendSink)?

    enum Sim {
        case think(Double)
        case step(Step, Double)
        case answer([Block])
        case ask(Ask)
    }

    init(capabilities: Capabilities? = nil) {
        if let capabilities {
            self.capabilities = capabilities
        } else {
            #if DEBUG
            let realCaps = ProcessInfo.processInfo.arguments.contains("-PuppyOneRealCaps")
            self.capabilities = realCaps ? .real : .all
            #else
            self.capabilities = .all
            #endif
        }
        let d = SampleData.load()
        shapes = d.shapes; shapeOrder = d.shapeOrder; quietColors = d.quietColors
        initialUser = d.user; initialPlan = d.plan
        computers = d.computers; initialComputers = d.computers
        fs = d.fs; commits = d.commits; changes = d.changes; diffs = d.diffs; bodies = d.bodies
        let names = Dictionary(uniqueKeysWithValues: d.computers.map { ($0.id, $0.name) })
        let models = d.chats.map { ChatModel(chat: $0, computerName: names[$0.c]) }
        initialChats = models
        for ch in models {
            handles[ch.id] = SampleChatHandle(chat: ch, backend: self)
        }
    }

    func attach(sink: any BackendSink) { self.sink = sink }

    func start() { startSampleWork() }

    func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool {
        let inTest = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
        return !inTest && !ProcessInfo.processInfo.arguments.contains("-PuppyOneSampleData")
    }

    // MARK: Account

    func signIn() {
        sink?.backendDidUpdateAccount(
            AccountInfo(state: .signedIn, email: initialUser.email, error: nil),
            signedIn: true
        )
    }

    func signOut() {
        sink?.backendDidUpdateAccount(
            AccountInfo(state: .signedOut, email: initialUser.email, error: nil),
            signedIn: false
        )
    }

    func cancelSignIn() { sink?.backendDidOpenSignInURL(nil) }

    // MARK: Computers & Sessions

    func refresh() {}
    func loadSessions(computerId: String) {}

    // MARK: Chats

    func makeNewChatId() -> String { nextId("n") }
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool { chat.turns.isEmpty && chat.sessionId == nil }
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool { true }

    func registerChat(_ chat: ChatModel) {
        handles[chat.id] = SampleChatHandle(chat: chat, backend: self)
    }

    func openChat(chat: ChatModel, onChange: @escaping @MainActor () -> Void) throws -> any ChatHandle {
        let handle = handles[chat.id] ?? SampleChatHandle(chat: chat, backend: self)
        if !running.contains(chat.id) { handle.syncFromModel(chat) }
        handles[chat.id] = handle
        return handle
    }

    func backgroundChatHandle(_ chatId: String) -> (any ChatHandle)? { handles[chatId] }

    func renameChat(_ chatId: String, to name: String) {
        handles[chatId]?.title = name
    }

    func deleteChat(_ chatId: String) {
        running.remove(chatId)
        handles[chatId] = nil
    }

    func agents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind] { AgentKind.allCases }

    // MARK: Simulation

    fileprivate func sendMessage(handle: SampleChatHandle, text: String, attachments: [String]) {
        guard let c = computer(handle.computerId) else { return }
        var turn = Turn(u: text)
        turn.attachments = attachments
        if handle.turns.isEmpty || handle.title == "New chat" { handle.title = String(text.prefix(28)) }
        if c.status == .offline {
            turn.queued = true
            turn.startedAt = nil
            handle.turns.append(turn)
            handle.state = .queued
            return
        }
        handle.turns.append(turn)
        handle.state = .working
        handle.timeLabel = "Now"
        let script = genericScript(handle: handle, text: text)
        if c.status == .asleep || c.status == .waking {
            wake(computerId: c.id)
            Task { try? await Task.sleep(for: .seconds(6)); self.run(handle.id, script) }
        } else {
            run(handle.id, script)
        }
    }

    fileprivate func stopChat(handle: SampleChatHandle) {
        guard handle.state == .working, var t = handle.turns.last else { return }
        for s in t.steps.indices where t.steps[s].live == true { t.steps[s].live = false; t.steps[s].m = "stopped" }
        t.a.append(Block(t: "note", text: "Stopped."))
        t.worked = elapsed(t)
        handle.turns[handle.turns.count - 1] = t
        handle.state = .done
        handle.timeLabel = nowLabel
        running.remove(handle.id)
    }

    fileprivate func approveChat(handle: SampleChatHandle, decision: Decision) {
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

    private func startSampleWork() {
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
    private func computer(_ cid: String) -> Computer? { computers.first { $0.id == cid } }
    private func cidx(_ cid: String) -> Int? { computers.firstIndex { $0.id == cid } }
    private func nextId(_ prefix: String) -> String { counter += 1; return "\(prefix)\(counter)" }
    private var nowLabel: String { Date.now.formatted(date: .omitted, time: .shortened) }
    private func publishComputers() { sink?.backendDidUpdateComputers(computers, spaces: [], loadState: .ready) }

    // MARK: Local sample files & history

    func rootFolders(computerId: String) -> [FileNode] { fs[computerId] ?? [] }

    func fileNode(computerId: String, path: [String]) -> FileNode? {
        var kids = fs[computerId] ?? []
        var found: FileNode?
        for p in path {
            guard let n = kids.first(where: { $0.n == p }) else { return nil }
            found = n
            kids = n.kids ?? []
        }
        return found
    }

    func fileBody(computerId: String, path: [String]) -> FileBody? {
        bodies["\(computerId):\(path.joined(separator: "/"))"]
    }

    func sampleCommits(computerId: String) -> [Commit] { commits[computerId] ?? [] }
    func sampleChanges(computerId: String) -> [FileChange] { changes[computerId] ?? [] }
    func sampleDiff(path: String, add: Int, del: Int) -> [DiffLine] { diffs[path] ?? DiffLine.generic(path: path, add: add, del: del) }

    func restoreCommit(computerId: String, commitId: String) {
        guard let c = commits[computerId]?.first(where: { $0.id == commitId }) else { return }
        let undo = Commit(
            id: nextId("r"), day: "Today", tm: nowLabel, a: "you", msg: "Restore “\(c.msg)”", chat: nil,
            files: c.files.map { FileChange(st: "M", path: $0.path, add: $0.del, del: $0.add) }
        )
        commits[computerId, default: []].insert(undo, at: 0)
    }

    // MARK: Computer actions & terminal

    func wake(computerId: String) {
        guard let i = cidx(computerId), computers[i].status == .asleep else { return }
        computers[i].status = .waking
        publishComputers()
        Task {
            try? await Task.sleep(for: .seconds(6))
            if let i = cidx(computerId) { computers[i].status = .running; publishComputers() }
        }
    }

    func sleep(computerId: String) {
        if let i = cidx(computerId), computers[i].isCloud { computers[i].status = .asleep; publishComputers() }
    }

    func restart(computerId: String) {
        guard let i = cidx(computerId) else { return }
        computers[i].status = .restarting
        publishComputers()
        for h in handles.values where h.computerId == computerId && h.state == .working {
            stopChat(handle: h)
            sink?.backendDidChangeChat(h.id, immediate: true)
        }
        Task {
            try? await Task.sleep(for: .seconds(4))
            if let i = cidx(computerId) { computers[i].status = .running; publishComputers() }
        }
    }

    func renameComputer(computerId: String, to name: String) {
        if let i = cidx(computerId), !name.isEmpty { computers[i].name = name; publishComputers() }
    }

    func setLook(computerId: String, shape: String, color: String) {
        guard let i = cidx(computerId) else { return }
        computers[i].shape = shape; computers[i].color = color
        publishComputers()
    }

    func setSleepAfter(computerId: String, _ value: String) {
        if let i = cidx(computerId) { computers[i].sleepAfter = value; publishComputers() }
    }

    func deleteComputer(computerId: String) {
        computers.removeAll { $0.id == computerId }
        for id in handles.values.filter({ $0.computerId == computerId }).map(\.id) {
            running.remove(id); handles[id] = nil
        }
        publishComputers()
    }

    func createComputer(name: String, shape: String, color: String, size: String, region: String) -> String? {
        let id = nextId("m")
        computers.append(Computer(id: id, name: name, shape: shape, color: color, kind: "cloud", status: .creating,
                                  size: size, region: region, hw: nil, seen: nil, folders: ["workspace"]))
        fs[id] = [FileNode(n: "workspace", d: "Now", sz: nil, kids: [])]
        createProgress[id] = 0
        publishComputers()
        Task { @MainActor in
            for p in stride(from: 0.1, through: 1.0, by: 0.1) {
                try? await Task.sleep(for: .milliseconds(650))
                self.createProgress[id] = p
            }
            if let i = self.cidx(id) { self.computers[i].status = .running; self.publishComputers() }
            self.createProgress[id] = nil
        }
        return id
    }

    func createProgress(computerId: String) -> Double? { createProgress[computerId] }
    func terminalLog(computerId: String) -> [String] { terminal[computerId] ?? [] }

    func runTerminal(computerId: String, folder: String?, line: String) {
        let prompt = "\(computer(computerId)?.name.lowercased().replacingOccurrences(of: " ", with: "-") ?? "pc") \(folder ?? "~") $ \(line)"
        var out: [String] = [prompt]
        let kids = folder.flatMap { fileNode(computerId: computerId, path: $0.split(separator: "/").map(String.init))?.kids } ?? rootFolders(computerId: computerId)
        let parts = line.split(separator: " ").map(String.init)
        switch parts.first ?? "" {
        case "": break
        case "ls": out += [kids.map { $0.isFolder ? "\($0.n)/" : $0.n }.joined(separator: "  ")]
        case "pwd": out += ["/" + (folder ?? "home")]
        case "whoami": out += [initialUser.name.lowercased()]
        case "date": out += [Date.now.formatted()]
        case "echo": out += [parts.dropFirst().joined(separator: " ")]
        case "git":
            out += parts.dropFirst().first == "log"
                ? (commits[computerId] ?? []).prefix(5).map { "\($0.id)  \($0.msg)" }
                : ["On branch main", "nothing to commit, working tree clean"]
        case "clear": terminal[computerId] = []; return
        case "help": out += ["ls  pwd  cd  echo  git status  git log  date  whoami  clear"]
        default: out += ["\(parts[0]): command not found"]
        }
        terminal[computerId, default: []] += out
    }
}

@MainActor
private final class SampleChatHandle: ChatHandle {
    let id: String
    let computerId: String
    var folder: String?
    var title: String
    var timeLabel: String
    var state: ChatState
    var turns: [Turn]
    var alwaysAllow: Bool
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

    func snapshot() -> ChatSnapshot {
        ChatSnapshot(
            turns: turns,
            state: state,
            sessionId: nil,
            title: title,
            timeLabel: timeLabel,
            approvalId: state == .approval ? "sample" : nil,
            canAllowAlways: true,
            teammate: false,
            error: nil
        )
    }

    func send(text: String, attachments: [String]) throws {
        backend?.sendMessage(handle: self, text: text, attachments: attachments)
    }

    func stop() { backend?.stopChat(handle: self) }

    func approve(requestId: String, decision: Decision) {
        backend?.approveChat(handle: self, decision: decision)
    }

    func leave() {}
}
