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

    @ObservationIgnored var computers: [Computer]
    @ObservationIgnored var handles: [String: SampleChatHandle] = [:]
    @ObservationIgnored var running: Set<String> = []
    @ObservationIgnored private var counter = 0
    @ObservationIgnored weak var sink: (any BackendSink)?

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
        let models = d.chats.map { raw -> ChatModel in
            let model = ChatModel(chat: raw, computerName: names[raw.c])
            if model.st == .approval && model.approvalId == nil {
                model.approvalId = "sample-approval-\(model.id)"
            }
            return model
        }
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
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool { chat.approvalId != nil }
    func registerChat(_ chat: ChatModel) { handles[chat.id] = SampleChatHandle(chat: chat, backend: self) }

    func openChat(chat: ChatModel, onChange: @escaping @MainActor () -> Void) throws -> any ChatHandle {
        let handle = handles[chat.id] ?? SampleChatHandle(chat: chat, backend: self)
        if !running.contains(chat.id) { handle.syncFromModel(chat) }
        handles[chat.id] = handle
        return handle
    }

    func backgroundChatHandle(_ chatId: String) -> (any ChatHandle)? { handles[chatId] }
    func renameChat(_ chatId: String, to name: String) { handles[chatId]?.title = name }
    func deleteChat(_ chatId: String) { running.remove(chatId); handles[chatId] = nil }
    func agents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind] { AgentKind.allCases }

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

    // MARK: Helpers

    func computer(_ cid: String) -> Computer? { computers.first { $0.id == cid } }
    private func cidx(_ cid: String) -> Int? { computers.firstIndex { $0.id == cid } }
    private func nextId(_ prefix: String) -> String { counter += 1; return "\(prefix)\(counter)" }
    var nowLabel: String { Date.now.formatted(date: .omitted, time: .shortened) }
    private func publishComputers() { sink?.backendDidUpdateComputers(computers, spaces: [], loadState: .ready) }
}
