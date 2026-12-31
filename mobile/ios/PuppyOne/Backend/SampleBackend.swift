import Foundation
import Observation
import Synchronization

/// Offline preview & screenshot backend powered by bundled `sample-data.json` and a small script simulator.
@MainActor @Observable
final class SampleBackend: Backend, AccountService, ComputerDirectory, ChatService, ComputerAdmin,
    ComputerProvisioning, ChatEditing, TerminalService, LocalContent {
    /// When true, the sample offers only what the real backend can do today (`-PuppyOneRealCaps`):
    /// the services the bridge does not export yet are withheld, so their controls disappear.
    let onlyRealServices: Bool
    let initialState: BackendInitialState
    let syncsRemoteHistory = false
    var acceptsAttachments: Bool { !onlyRealServices }

    var account: any AccountService { self }
    var directory: any ComputerDirectory { self }
    var chats: any ChatService { self }
    var files: (any FileBrowser)? { nil }
    var screen: (any ScreenService)? { nil }
    var agents: (any CloudAgentService)? { nil }
    var admin: (any ComputerAdmin)? { onlyRealServices ? nil : self }
    var provisioning: (any ComputerProvisioning)? { onlyRealServices ? nil : self }
    var chatEditing: (any ChatEditing)? { onlyRealServices ? nil : self }
    var terminal: (any TerminalService)? { onlyRealServices ? nil : self }
    var localContent: (any LocalContent)? { self }

    // Observable sample-only state accessed through `SampleContent` and `ComputerAdmin`.
    var fs: [String: [FileNode]]
    var commitsByComputer: [String: [Commit]]
    var changesByComputer: [String: [FileChange]]
    var diffsByPath: [String: [DiffLine]]
    var bodiesByKey: [String: FileBody]
    var createProgressByComputer: [String: Double] = [:]
    var terminalLogs: [String: [String]] = [:]

    @ObservationIgnored var computers: [Computer]
    @ObservationIgnored var handles: [String: SampleChatHandle] = [:]
    @ObservationIgnored var running: Set<String> = []
    @ObservationIgnored private var counter = 0
    #if DEBUG
    @ObservationIgnored private var failHistoryOnce = ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_HISTORY_RETRY"] == "1"
    #endif
    @ObservationIgnored weak var sink: (any BackendSink)?
    @ObservationIgnored private let sampleUser: UserInfo

    enum Sim {
        case think(Double)
        case step(Step, Double)
        case answer([Block])
        case ask(Ask)
    }

    init(onlyRealServices: Bool? = nil) {
        if let onlyRealServices {
            self.onlyRealServices = onlyRealServices
        } else {
            #if DEBUG
            self.onlyRealServices = ProcessInfo.processInfo.arguments.contains("-PuppyOneRealCaps")
            #else
            self.onlyRealServices = false
            #endif
        }
        let d = SampleData.load()
        sampleUser = d.user
        var machines = d.computers
        var files = d.fs
        #if DEBUG
        let environment = ProcessInfo.processInfo.environment
        if environment["PUPPYONE_SAMPLE_LONG_FOLDER"] == "1",
           let index = files["todo"]?.firstIndex(where: { $0.n == "workspace" }) {
            files["todo"]?[index].kids = (1...40).map { FileNode(n: "Folder \($0)", d: "Now", kids: []) }
        }
        if environment["PUPPYONE_SAMPLE_HOST_CHATS"] == "1" {
            let grants = environment["PUPPYONE_SAMPLE_PROJECTS"] == "1" ? ["one"] : ["one", "two"]
            machines.insert(Computer(id: "device:pc", name: "Office PC", shape: "thinkpad", color: "#667780",
                                     kind: "device", status: .online, folders: grants,
                                     folderLabels: ["one": "One", "two": "Two", "read-only": "Files"],
                                     registration: "preview"), at: 0)
        }
        #endif
        computers = machines
        fs = files
        commitsByComputer = d.commits
        changesByComputer = d.changes
        diffsByPath = d.diffs
        bodiesByKey = d.bodies
        let names = Dictionary(uniqueKeysWithValues: d.computers.map { ($0.id, $0.name) })
        let models = d.chats.map { raw -> ChatModel in
            let model = ChatModel(chat: raw, computerName: names[raw.c])
            // The bundled archive contains saved sample conversations, with no network identity.
            if model.st != .draft { model.sessionId = "sample-session-" + raw.id }
            if model.st == .approval && model.approvalId == nil {
                model.approvalId = "sample-approval-\(model.id)"
            }
            return model
        }
        initialState = BackendInitialState(
            startError: nil,
            loadState: .ready,
            signedIn: true,
            account: nil,
            user: d.user,
            plan: d.plan,
            computers: machines,
            chats: models,
            foldedComputers: ["p44", "issues"],
            shapes: d.shapes,
            shapeOrder: d.shapeOrder,
            quietColors: d.quietColors
        )
        #if DEBUG
        if environment["PUPPYONE_SAMPLE_LONG_READING"] == "1" {
            let sections = (1...50).map { Block(t: "p", text: "Section \($0)") }
            let previous = [2, 22, 1, 11, 3, 26, 1].enumerated().map { index, count in
                Turn(u: "Earlier question \(index)", a: (1...count).map { Block(t: "p", text: "Earlier answer \($0)") })
            }
            models.first { $0.id == "c1" }?.turns = previous + [Turn(u: "Review the document", a: sections)]
            bodiesByKey["todo:workspace/README.md"] = FileBody(kind: "md", blocks: sections)
        }
        #endif
        for ch in models {
            handles[ch.id] = SampleChatHandle(chat: ch, backend: self)
        }
    }

    func attach(sink: any BackendSink) {
        self.sink = sink
        #if DEBUG
        (sink as? MachineDirectorySink)?.didReadMachines(loaded: true, issue: nil)
        #endif
    }
    func start() { startSampleWork() }

    // MARK: AccountService

    func shouldRequestNotifications(account: AccountInfo?, loadState: LoadState) -> Bool {
        let inTest = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
        return !inTest && !ProcessInfo.processInfo.arguments.contains("-PuppyOneSampleData")
    }

    func signIn() {
        sink?.backendDidUpdateAccount(
            AccountInfo(state: .signedIn, email: sampleUser.email, error: nil),
            signedIn: true
        )
    }

    func signOut() {
        sink?.backendDidUpdateAccount(
            AccountInfo(state: .signedOut, email: sampleUser.email, error: nil),
            signedIn: false
        )
    }

    func cancelSignIn() { sink?.backendDidOpenSignInURL(nil) }

    // MARK: ComputerDirectory

    func refresh() {
        publishComputers()
    }
    func loadSessions(computerId: String) { _ = computerId }

    // MARK: ChatService

    func makeNewChatId() -> String { nextId("n") }
    func shouldAutoFocusEmptyChat(_ chat: ChatModel) -> Bool { chat.turns.isEmpty && chat.sessionId == nil }
    func canDecideApproval(chat: ChatModel, isOpen: Bool) -> Bool { chat.approvalId != nil }

    func openChat(chat: ChatModel, onChange: @escaping @MainActor @Sendable () -> Void) throws -> any ChatHandle {
        let handle = handles[chat.id] ?? SampleChatHandle(chat: chat, backend: self)
        if !running.contains(chat.id) { handle.syncFromModel(chat) }
        handles[chat.id] = handle
        return handle
    }

    func existingChatHandle(_ chatId: String) -> (any ChatHandle)? { handles[chatId] }
    func availableAgents(on computerId: String?, cached: ComputerAgentsInfo?) -> [AgentKind] { AgentKind.allCases }

    // MARK: LocalContent

    func rootFolders(computerId: String) -> [FileNode] { fs[computerId] ?? [] }

    #if DEBUG
    @ObservationIgnored private var workspaceReads = 0
    #endif

    func fileNode(computerId: String, path: [String]) -> FileNode? {
        var kids = fs[computerId] ?? []
        var found: FileNode?
        for p in path {
            guard let n = kids.first(where: { $0.n == p }) else { return nil }
            found = n
            kids = n.kids ?? []
        }
        #if DEBUG
        // Each re-list observes one new external item, independently of Home or Chat refreshes.
        if computerId == "todo", path == ["workspace"],
           ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_FILE_UPDATES"] == "1" {
            let changes = (0..<workspaceReads).map { FileNode(n: "Incoming-\($0)", d: "Now", kids: []) }
            found?.kids?.insert(contentsOf: changes, at: 0)
            workspaceReads += 1
        }
        #endif
        return found
    }

    func fileBody(computerId: String, path: [String]) -> FileBody? {
        bodiesByKey["\(computerId):\(path.joined(separator: "/"))"]
    }

    func commits(computerId: String) -> [Commit] { commitsByComputer[computerId] ?? [] }
    func changes(computerId: String) -> [FileChange] { changesByComputer[computerId] ?? [] }
    func diff(path: String, add: Int, del: Int) -> [DiffLine] { diffsByPath[path] ?? DiffLine.generic(path: path, add: add, del: del) }

    func restoreCommit(computerId: String, commitId: String) {
        guard let c = commitsByComputer[computerId]?.first(where: { $0.id == commitId }) else { return }
        let undo = Commit(
            id: nextId("r"), day: "Today", tm: nowLabel, a: "you", msg: "Restore “\(c.msg)”", chat: nil,
            files: c.files.map { FileChange(st: "M", path: $0.path, add: $0.del, del: $0.add) }
        )
        commitsByComputer[computerId, default: []].insert(undo, at: 0)
    }

    // MARK: TerminalService

    func terminalLog(computerId: String) -> [String] { terminalLogs[computerId] ?? [] }

    func runTerminal(computerId: String, folder: String?, line: String) {
        let prompt = "\(computer(computerId)?.name.lowercased().replacingOccurrences(of: " ", with: "-") ?? "pc") \(folder ?? "~") $ \(line)"
        var out: [String] = [prompt]
        let kids = folder.flatMap { fileNode(computerId: computerId, path: $0.split(separator: "/").map(String.init))?.kids } ?? rootFolders(computerId: computerId)
        let parts = line.split(separator: " ").map(String.init)
        switch parts.first ?? "" {
        case "": break
        case "ls": out += [kids.map { $0.isFolder ? "\($0.n)/" : $0.n }.joined(separator: "  ")]
        case "pwd": out += ["/" + (folder ?? "home")]
        case "whoami": out += [sampleUser.name.lowercased()]
        case "date": out += [Date.now.formatted()]
        case "echo": out += [parts.dropFirst().joined(separator: " ")]
        case "git":
            out += parts.dropFirst().first == "log"
                ? (commitsByComputer[computerId] ?? []).prefix(5).map { "\($0.id)  \($0.msg)" }
                : ["On branch main", "nothing to commit, working tree clean"]
        case "clear":
            terminalLogs[computerId] = []
            return
        case "help": out += ["ls  pwd  cd  echo  git status  git log  date  whoami  clear"]
        default: out += ["\(parts[0]): command not found"]
        }
        terminalLogs[computerId, default: []] += out
    }

    // MARK: ComputerAdmin

    func wake(computerId: String) {
        guard let i = cidx(computerId), computers[i].status == .asleep else { return }
        computers[i].status = .waking
        publishComputers()
        Task {
            try? await Task.sleep(for: .seconds(6))
            if let i = cidx(computerId) {
                computers[i].status = .running
                publishComputers()
            }
        }
    }

    func sleep(computerId: String) {
        if let i = cidx(computerId), computers[i].isCloud {
            computers[i].status = .asleep
            publishComputers()
        }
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
            if let i = cidx(computerId) {
                computers[i].status = .running
                publishComputers()
            }
        }
    }

    func renameComputer(computerId: String, to name: String) {
        if let i = cidx(computerId), !name.isEmpty {
            computers[i].name = name
            publishComputers()
        }
    }

    func setLook(computerId: String, shape: String, color: String) {
        guard let i = cidx(computerId) else { return }
        computers[i].shape = shape
        computers[i].color = color
        publishComputers()
    }

    func setSleepAfter(computerId: String, _ value: String) {
        if let i = cidx(computerId) {
            computers[i].sleepAfter = value
            publishComputers()
        }
    }

    func deleteComputer(computerId: String) {
        computers.removeAll { $0.id == computerId }
        for id in handles.values.filter({ $0.computerId == computerId }).map(\.id) {
            running.remove(id)
            handles[id] = nil
        }
        publishComputers()
    }

    // MARK: ComputerProvisioning

    var choosesSizeAndRegion: Bool { true }

    var requiresOrganization: Bool { false }

    func createComputer(_ intent: CreationIntent) async throws -> String {
        #if DEBUG
        let environment = ProcessInfo.processInfo.environment
        if let reason = environment["PuppyOneCreateFails"], !reason.isEmpty {
            try await Task.sleep(for: .milliseconds(600))
            let problem: CreationProblem = environment["PuppyOneCreateProblem"] == "project-limit"
                ? .projectLimitReached : .other
            throw MobileError.Creation(problem: problem, reason: reason)
        }
        #endif
        let id = nextId("m")
        computers.append(Computer(id: id, name: intent.name, shape: intent.shape, color: intent.color, kind: "cloud", status: .creating,
                                  size: "Small · 2 vCPU · 4 GB", region: "Singapore", hw: nil, seen: nil, folders: ["workspace"]))
        fs[id] = [FileNode(n: "workspace", d: "Now", sz: nil, kids: [])]
        createProgressByComputer[id] = 0
        publishComputers()
        Task { @MainActor in
            for p in stride(from: 0.1, through: 1.0, by: 0.1) {
                try? await Task.sleep(for: .milliseconds(650))
                self.createProgressByComputer[id] = p
            }
            if let i = self.cidx(id) {
                self.computers[i].status = .running
                self.publishComputers()
            }
            self.createProgressByComputer[id] = nil
        }
        return id
    }

    func createProgress(computerId: String) -> Double? { createProgressByComputer[computerId] }

    // MARK: ChatEditing

    func renameChat(_ chatId: String, to name: String) { handles[chatId]?.title = name }
    func deleteChat(_ chatId: String) {
        running.remove(chatId)
        handles[chatId] = nil
    }

    // MARK: Helpers

    func computer(_ cid: String) -> Computer? { computers.first { $0.id == cid } }
    private func cidx(_ cid: String) -> Int? { computers.firstIndex { $0.id == cid } }
    private func nextId(_ prefix: String) -> String {
        counter += 1
        return "\(prefix)\(counter)"
    }
    var nowLabel: String { Date.now.formatted(date: .omitted, time: .shortened) }
    private func publishComputers() { sink?.backendDidUpdateComputers(computers, spaces: [], loadState: .ready) }
}

#if DEBUG
private final class SampleHistory: ServerHistoryFeedProtocol {
    private let updates: Mutex<ArraySlice<PersonalHistoryUpdate>>

    init(_ updates: [PersonalHistoryUpdate]) {
        self.updates = Mutex(updates[...])
    }

    func nextHistory() async throws -> PersonalHistoryUpdate? {
        updates.withLock { $0.popFirst() }
    }

    func stopHistory() {
        updates.withLock { $0.removeAll() }
    }
}

extension SampleBackend: PersonalHistory {
    func refreshPersonal() {}

    func historyFeed(for locations: [AgentLocation]) throws -> any ServerHistoryFeedProtocol {
        var issue: String?
        return SampleHistory(locations.enumerated().map { index, location in
            let change: PersonalHistoryChange
            do {
                change = .available(page: try sampleHistory(at: location))
            } catch {
                issue = (error as? MobileError)?.text ?? error.localizedDescription
                change = .unavailable
            }
            return PersonalHistoryUpdate(folder: location.folder, admission: location.admission,
                                         change: change, loading: index + 1 < locations.count, issue: issue)
        })
    }

    private func sampleHistory(at location: AgentLocation) throws -> PersonalHistoryPage {
        let computer = location.computer
        let folder = location.folder
        guard computer == "device:pc", self.computer(computer)?.canSend(in: folder) == true else {
            throw AppStore.ServiceUnavailable()
        }
        if ProcessInfo.processInfo.environment["PUPPYONE_SAMPLE_PROJECTS"] == "1" { return sampleProjects(computer) }
        if folder == "two" && failHistoryOnce {
            failHistoryOnce = false
            throw MobileError.Failed(reason: "Couldn’t read chats.")
        }
        let row = SessionInfo(id: "same-id", computerId: computer, title: "From \(folder)", agentId: "antigravity",
                              ownerName: nil, updatedAt: "2026-12-14T00:00:00Z", shared: false, activity: nil)
        let previous = SessionInfo(id: "history-only", computerId: computer, title: "Previous chat", agentId: "antigravity",
                                   ownerName: nil, updatedAt: "2026-12-13T00:00:00Z", shared: false, activity: nil)
        return PersonalHistoryPage(projects: [], historyOnly: [previous], rows: [row], complete: true)
    }
}
#endif
