import Foundation
import Observation
import SwiftUI
import UIKit
import UserNotifications

/// Where the phone can go. The stack lives in the store so actions (send a new chat, open a file) can navigate.
enum Route: Hashable {
    case chat(String)
    /// A computer's page: its chats, and the row of all computers in the bar.
    case computer(String)
    /// What's on it: files, screen, history, settings.
    case computerDetails(String)
    case folder(String, [String])
    case file(String, [String])
    case commit(String, String)
    case diff(String, String?, String)
    case computers
    case newComputer
    case useOwnComputer
    case settings
    case terminal(String, String?)
}

enum ComputerTab: String, CaseIterable { case files = "Files", screen = "Screen", history = "History", settings = "Settings" }
enum Appearance: String, CaseIterable { case system = "System", light = "Light", dark = "Dark" }
enum Decision { case once, always, deny }

/// Where a new chat will work: a computer and, optionally, one of its folders.
struct Place: Hashable { var cid: String; var folder: String? }

/// Actions the active backend supports; views hide buttons whose capability is false.
struct Capabilities: Equatable {
    /// Rename, look, sleep, wake, restart, delete, and Sleep After on a computer.
    var computerActions: Bool
    var createComputer: Bool
    var terminal: Bool
    /// Rename and delete chats.
    var chatEdits: Bool
    var attachments: Bool

    static let all = Capabilities(computerActions: true, createComputer: true, terminal: true, chatEdits: true, attachments: true)
    static let real = Capabilities(computerActions: false, createComputer: false, terminal: false, chatEdits: false, attachments: false)
}

/// The app's state and every action. The app reads the shared Rust core (the same account, computers and
/// sessions as desktop); previews run on the sample data, worked by a small simulation.
@MainActor @Observable
final class Store {
    static let shared = Store(sample: false)
    /// Previews and tests.
    static func sample() -> Store { Store(sample: true) }
    #if DEBUG
    /// Debug-only isolated store driven by Rust bridge's scripted `MobileAgents`
    /// demo (`-PuppyOneByoDemo <menu|waking|device-code>`), never touching the
    /// signed-in account or real cloud computers.
    static func byoDemo(mode: String) -> Store { Store(byoDemoMode: mode) }
    #endif

    /// The core; `nil` when this store runs on the sample data.
    @ObservationIgnored let core: Mobile?
    let isSample: Bool
    let capabilities: Capabilities
    var account: AccountInfo?
    /// The sign-in page to show while the core waits for its callback.
    var signInURL: URL?
    var loadState: LoadState = .idle
    var spaces: [SpaceInfo] = []
    /// Why the app cannot reach its account (no bundled configuration, no secure storage).
    var startError: String?
    /// Chats the core is following now, by chat id.
    @ObservationIgnored var open: [String: LiveChat] = [:]
    /// Per-chat turn conversion cache so unchanged turns are reused across refreshes.
    @ObservationIgnored var turnCaches: [String: TurnCache] = [:]
    /// Coalesces high-frequency chat refresh events (50ms window per chat).
    @ObservationIgnored lazy var chatCoalescer = Coalescer<String>(window: .milliseconds(50)) { [weak self] id in
        self?.refreshChat(id)
    }
    /// Each computer's files: closed, opening (with desktop's stage line), open or failed.
    var filesState: [String: FilesState] = [:]
    /// Each computer's live screen while a view shows it.
    var screens: [String: ScreenFeed] = [:]
    /// Personal BYO CLIs controller (Claude Code, Codex, Copilot, …) backed by core.
    @ObservationIgnored var personalAgents: MobileAgents?
    /// Latest snapshot of each cloud computer's CLIs, models, and status row.
    var computerAgents: [String: ComputerAgentsInfo] = [:]
    /// Cached per-computer presence, recomputed only when computers or chat states change.
    var presence: [String: Presence] = [:]
    /// Most recently copied one-time device code.
    var copiedDeviceCode: String?

    var signedIn = true
    var user: UserInfo
    var plan: PlanInfo?
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    var quietColors: [String]
    var computers: [Computer]
    var fs: [String: [FileNode]]
    /// Per-chat observable models, keyed by chat id.
    var chatsById: [String: ChatModel] = [:]
    /// Chat ids ordered by most recent update.
    var chatOrder: [String] = []
    var commits: [String: [Commit]]
    var changes: [String: [FileChange]]
    var diffs: [String: [DiffLine]]
    var bodies: [String: FileBody]

    var path: [Route] = []
    var showNewChat = false
    var newChatPlace: Place?
    var newChatText = ""
    var folded: Set<String> = ["p44", "issues"]
    var appearance: Appearance = .system
    var notifyFinish = true
    var notifyNeedsMe = true
    var notifySleepWake = false
    var askBeforeCommands = true
    var tookOver: Set<String> = []
    var islandExpanded = false
    var createProgress: [String: Double] = [:]
    var terminal: [String: [String]] = [:]
    var computerTab: [String: ComputerTab] = [:]
    private var counter = 0

    private init(sample: Bool) {
        self.isSample = sample
        #if DEBUG
        let realCaps = ProcessInfo.processInfo.arguments.contains("-PuppyOneRealCaps")
        self.capabilities = (sample && !realCaps) ? .all : .real
        #else
        self.capabilities = sample ? .all : .real
        #endif
        let d = SampleData.load()
        shapes = d.shapes; shapeOrder = d.shapeOrder; quietColors = d.quietColors
        if sample {
            core = nil
            user = d.user; plan = d.plan
            computers = d.computers; fs = d.fs; commits = d.commits; changes = d.changes
            diffs = d.diffs; bodies = d.bodies
            let names = Dictionary(uniqueKeysWithValues: computers.map { ($0.id, $0.name) })
            setChats(d.chats.map { ChatModel(chat: $0, computerName: names[$0.c]) })
            recomputePresence()
            #if DEBUG
            if StressFeed.targetChatId != nil {
                StressFeed.start(on: self)
                return
            }
            #endif
            startSampleWork()
            return
        }
        user = UserInfo(name: "", email: ""); plan = nil
        open = [:]
        computers = []; fs = [:]; chatsById = [:]; chatOrder = []; commits = [:]; changes = [:]; diffs = [:]; bodies = [:]
        signedIn = false
        let events = CoreEvents()
        core = Core.start(events)
        if core == nil { startError = String(localized: "This build has no account service.") }
        events.store = self
        if let core {
            account = core.account()
            personalAgents = core.agents(events: CoreAgentsListener(store: self))
        }
        #if DEBUG
        // `-PuppyOneSignIn` starts the sign-in at launch (checks without tapping).
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneSignIn") {
            Task { try? await Task.sleep(for: .seconds(2)); self.signIn() }
        }
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneNewChat") {
            Task { try? await Task.sleep(for: .seconds(3)); self.showNewChat = true }
        }
        #endif
    }

    #if DEBUG
    private init(byoDemoMode: String) {
        self.isSample = false
        self.capabilities = .real
        let d = SampleData.load()
        shapes = d.shapes; shapeOrder = d.shapeOrder; quietColors = d.quietColors
        core = nil
        user = UserInfo(name: "Demo", email: "demo@puppyone.local"); plan = nil
        signedIn = true
        computers = [
            Computer(
                id: ByoDemoLaunch.computerId,
                name: "Studio (Demo)",
                shape: "monitor",
                color: "#5D7D9C",
                kind: "cloud",
                status: .running,
                size: "4 vCPU · 8 GB",
                region: "us-west",
                hw: nil,
                seen: nil,
                folders: ["puppyone", "docs"]
            )
        ]
        fs = [:]; chatsById = [:]; chatOrder = []; commits = [:]; changes = [:]; diffs = [:]; bodies = [:]
        recomputePresence()
        personalAgents = debugByoDemoAgents(
            mode: byoDemoMode,
            computerId: ByoDemoLaunch.computerId,
            events: CoreAgentsListener(store: self, openUrls: false)
        )
        refreshAgents(ByoDemoLaunch.computerId)
    }
    #endif

    // MARK: the core's changes

    func apply(_ change: Change) {
        guard let core else { return }
        switch change {
        case .account:
            let a = core.account()
            account = a
            let wasIn = signedIn
            signedIn = a.state == .signedIn || a.state == .offline
            if let email = a.email { user = UserInfo(name: Self.displayName(email), email: email) }
            if !signedIn && wasIn && a.state != .restoring {
                chatCoalescer.cancelAll()
                for chat in open.values { chat.leave() }
                open = [:]
                turnCaches = [:]
                path = []; computers = []; chatsById = [:]; chatOrder = []; spaces = []; filesState = [:]
                for f in screens.values { f.close() }
                screens = [:]
                computerAgents = [:]
                presence = [:]
                copiedDeviceCode = nil
            }
        case .openUrl(let url):
            signInURL = URL(string: url)
        case .closeBrowser:
            signInURL = nil
        case .computers:
            loadState = core.loadState()
            spaces = core.spaces()
            let next = core.computers().map(Computer.init)
            let known = Set(computers.map(\.id))
            computers = next
            let ids = Set(next.map(\.id))
            removeChats { !ids.contains($0.c) }
            recomputePresence()
            for c in next where !known.contains(c.id) { core.loadSessions(computerId: c.id) }
        case .sessions(let cid):
            // Chats started here stay under their own id once their session exists; open chats keep their turns.
            let rows = core.sessions(computerId: cid)
            let byId = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let compName = computer(cid)?.name
            let local = allChats.filter { $0.c == cid && ($0.sessionId != nil || $0.id.hasPrefix("new-")) }
            let claimed = Set(local.compactMap(\.sessionId))
            var fresh: [ChatModel] = []
            for row in rows where !claimed.contains(row.id) {
                if let existing = chatsById[row.id], open[existing.id] != nil {
                    let updated = Chat.parseDate(row.updatedAt)
                    if existing.t.isEmpty { existing.t = row.title }
                    existing.updated = updated
                    existing.tm = updated.map(Chat.compactTime) ?? existing.tm
                    fresh.append(existing)
                } else {
                    fresh.append(ChatModel(session: row, computerName: compName))
                }
            }
            for ch in local {
                if let sid = ch.sessionId, let row = byId[sid] {
                    ch.updated = Chat.parseDate(row.updatedAt)
                    ch.tm = ch.updated.map(Chat.compactTime) ?? ch.tm
                }
            }
            let others = allChats.filter { $0.c != cid }
            let merged = (others + local + fresh).sorted { ($0.updated ?? .now) > ($1.updated ?? .now) }
            setChats(merged)
            recomputePresence()
        case .files(let cid):
            filesState[cid] = core.filesState(computerId: cid)
        }
    }

    /// Signed in with the computers loaded (sample: always, except headless runs and tests).
    var askForNotifications: Bool {
        if isSample {
            let inTest = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
            return !inTest && !ProcessInfo.processInfo.arguments.contains("-PuppyOneSampleData")
        }
        return account?.state == .signedIn && loadState == .ready
    }

    /// Pull to refresh: the computers, then each one's sessions.
    func reload() {
        guard let core else { return }
        core.refresh()
        for c in computers { core.loadSessions(computerId: c.id) }
    }

    private static func displayName(_ email: String) -> String {
        let local = email.split(separator: "@").first.map(String.init) ?? email
        return local.prefix(1).uppercased() + local.dropFirst()
    }

    // MARK: lookups

    func computer(_ id: String) -> Computer? { computers.first { $0.id == id } }
    func chat(_ id: String) -> ChatModel? { chatsById[id] }
    var allChats: [ChatModel] { chatOrder.compactMap { chatsById[$0] } }
    func chats(on cid: String) -> [ChatModel] { chatOrder.compactMap { chatsById[$0] }.filter { $0.c == cid } }
    func isBusy(_ cid: String) -> Bool { presence[cid]?.hasWorking == true }
    func shape(_ key: String) -> ShapeInfo? { shapes[key] }

    func setChats(_ list: [ChatModel]) {
        var map: [String: ChatModel] = [:]
        map.reserveCapacity(list.count)
        var order: [String] = []
        order.reserveCapacity(list.count)
        for ch in list {
            map[ch.id] = ch
            order.append(ch.id)
        }
        chatsById = map
        chatOrder = order
    }

    func insertChatAtTop(_ ch: ChatModel) {
        chatsById[ch.id] = ch
        chatOrder.removeAll { $0 == ch.id }
        chatOrder.insert(ch.id, at: 0)
    }

    func removeChats(where shouldRemove: (ChatModel) -> Bool) {
        let removedIds = Set(chatsById.values.filter(shouldRemove).map(\.id))
        guard !removedIds.isEmpty else { return }
        for id in removedIds { chatsById[id] = nil }
        chatOrder.removeAll { removedIds.contains($0) }
    }

    func node(_ cid: String, _ path: [String]) -> FileNode? {
        var kids = fs[cid] ?? []
        var found: FileNode?
        for p in path {
            guard let n = kids.first(where: { $0.n == p }) else { return nil }
            found = n
            kids = n.kids ?? []
        }
        return found
    }
    func rootFolders(_ cid: String) -> [FileNode] { fs[cid] ?? [] }

    /// The chat a cloud computer's live screen should hang on the island for (the chat on top of the stack).
    var islandChat: ChatModel? {
        guard case .chat(let id)? = path.last, let ch = chat(id), let c = computer(ch.c), c.isCloud, c.status != .creating else { return nil }
        return ch
    }

    private func cidx(_ cid: String) -> Int? { computers.firstIndex { $0.id == cid } }
    private func nextId(_ prefix: String) -> String { counter += 1; return "\(prefix)\(counter)" }
    private var nowLabel: String { Date.now.formatted(date: .omitted, time: .shortened) }

    // MARK: chats

    /// The Agents a chat on this computer can run: Hosted Puppyone Agent plus
    /// the Personal BYO CLIs reported by core for that computer.
    func agents(on cid: String?) -> [AgentKind] {
        if isSample { return AgentKind.allCases }
        var list: [AgentKind] = [.puppy]
        if let cid, let info = agentsInfo(for: cid), !info.unsupported {
            for cli in info.clis {
                let kind = AgentKind(agentId: cli.id)
                if !list.contains(kind) { list.append(kind) }
            }
        }
        return list
    }

    @discardableResult
    func newChat(on cid: String, folder: String?, agent: AgentKind, model: String?, effort: String? = nil, text: String) -> String {
        let id = core == nil ? nextId("n") : "new-\(UUID().uuidString)"
        let title = text.isEmpty ? "New chat" : String(text.prefix(28))
        let ch = ChatModel(
            id: id,
            c: cid,
            f: folder,
            a: agent.rawValue,
            model: model,
            effort: effort,
            t: title,
            tm: "Now",
            st: .draft,
            turns: [],
            computerName: computer(cid)?.name
        )
        insertChatAtTop(ch)
        recomputePresence()
        if !text.isEmpty { send(id, text: text) }
        return id
    }

    func send(_ chatId: String, text: String, attachments: [String] = []) {
        if core != nil {
            if let ch = chat(chatId) {
                if ch.turns.isEmpty || ch.t == "New chat" { ch.t = String(text.prefix(40)) }
                ch.updated = .now; ch.tm = Chat.compactTime(.now)
            }
            coreSend(chatId, text: text)
            return
        }
        guard let ch = chat(chatId), let c = computer(ch.c) else { return }
        var turn = Turn(u: text)
        turn.attachments = attachments
        if ch.turns.isEmpty || ch.t == "New chat" { ch.t = String(text.prefix(28)) }
        if c.status == .offline {
            turn.queued = true
            turn.startedAt = nil
            ch.turns.append(turn)
            ch.st = .queued
            ch.recomputePreview(computerName: c.name)
            recomputePresence()
            return
        }
        ch.turns.append(turn)
        ch.st = .working
        ch.tm = "Now"
        ch.recomputePreview(computerName: c.name)
        recomputePresence()
        let script = genericScript(ch, text: text)
        if c.status == .asleep || c.status == .waking {
            wake(c.id)
            Task { try? await Task.sleep(for: .seconds(6)); self.run(chatId, script) }
        } else {
            run(chatId, script)
        }
        LiveActivities.sync(self)
    }

    func stop(_ chatId: String) {
        if core != nil { open[chatId]?.stop(); refreshChat(chatId); return }
        guard let ch = chat(chatId), ch.st == .working, var t = ch.turns.last else { return }
        for s in t.steps.indices where t.steps[s].live == true { t.steps[s].live = false; t.steps[s].m = "stopped" }
        t.a.append(Block(t: "note", text: "Stopped."))
        t.worked = elapsed(t)
        ch.turns[ch.turns.count - 1] = t
        ch.st = .done
        ch.tm = nowLabel
        ch.recomputePreview(computerName: computer(ch.c)?.name)
        running.remove(chatId)
        recomputePresence()
        LiveActivities.sync(self)
    }

    func decide(_ chatId: String, _ d: Decision) {
        if core != nil { coreDecide(chatId, d); return }
        guard let ch = chat(chatId), ch.st == .approval, let ask = ch.turns.last?.ask else { return }
        ch.turns[ch.turns.count - 1].ask = nil
        if d == .always { ch.alwaysAllow = true }
        if d == .deny {
            ch.turns[ch.turns.count - 1].a.append(Block(t: "p", text: "好，没推。分支还在 `fix/windows-build`，想推的时候再叫我。"))
            ch.st = .done
            ch.tm = nowLabel
            ch.recomputePreview(computerName: computer(ch.c)?.name)
            recomputePresence()
            LiveActivities.sync(self)
            return
        }
        ch.st = .working
        ch.recomputePreview(computerName: computer(ch.c)?.name)
        recomputePresence()
        run(chatId, [
            .step(Step(k: .run, v: "Ran", o: ask.cmd, out: "To github.com:puppyone/puppyone.git\n * [new branch]      fix/windows-build -> fix/windows-build"), 2.4),
            .think(1.2),
            .answer([Block(t: "p", text: "推上去了：`fix/windows-build` 已经在 GitHub 上，别人现在能看到这个分支。")]),
        ])
        LiveActivities.sync(self)
    }

    /// Opens the new-chat sheet already pointed at a computer (and folder).
    func startNewChat(_ cid: String, folder: String?, text: String = "") {
        newChatPlace = Place(cid: cid, folder: folder)
        newChatText = text
        showNewChat = true
    }

    func renameChat(_ id: String, to name: String) {
        guard capabilities.chatEdits else { return }
        if let ch = chat(id), !name.isEmpty {
            ch.t = name
            recomputePresence()
        }
    }
    func deleteChat(_ id: String) {
        guard capabilities.chatEdits else { return }
        removeChats { $0.id == id }
        path.removeAll { $0 == .chat(id) }
        recomputePresence()
        LiveActivities.sync(self)
    }
    func setAgent(_ id: String, _ agent: AgentKind, model: String?, effort: String? = nil) {
        guard let ch = chat(id) else { return }
        ch.a = agent.rawValue
        ch.model = model
        ch.effort = effort
        ch.recomputePreview(computerName: computer(ch.c)?.name)
        let cid = ch.c
        if !isSample {
            selectPersonalAgent(cid, cliId: agent == .puppy ? nil : agent.rawValue, model: model, effort: effort)
        }
    }

    // MARK: simulation

    enum Sim {
        case think(Double)
        case step(Step, Double)
        case answer([Block])
        case ask(Ask)
    }
    private var running: Set<String> = []

    private func elapsed(_ t: Turn) -> Double { t.startedAt.map { Date.now.timeIntervalSince($0) } ?? (t.worked ?? 0) }

    private func run(_ chatId: String, _ script: [Sim]) {
        running.insert(chatId)
        Task { @MainActor in
            for ev in script {
                guard running.contains(chatId), let ch = chat(chatId), !ch.turns.isEmpty else { return }
                let n = ch.turns.count - 1
                let t0 = elapsed(ch.turns[n])
                let compName = computer(ch.c)?.name
                switch ev {
                case .think(let s):
                    try? await Task.sleep(for: .seconds(s))
                    appendSpan(chatId, Span(kind: "think", start: t0, end: t0 + s, label: "Thinking"))
                case .step(var st, let s):
                    st.live = true
                    if st.v == "Ran" { st.v = "Running" }
                    ch.turns[n].steps.append(st)
                    let at = ch.turns[n].steps.count - 1
                    ch.recomputePreview(computerName: compName)
                    recomputePresence()
                    LiveActivities.sync(self)
                    try? await Task.sleep(for: .seconds(s))
                    guard running.contains(chatId), let ch2 = chat(chatId), n < ch2.turns.count else { return }
                    ch2.turns[n].steps[at].live = false
                    if ch2.turns[n].steps[at].v == "Running" { ch2.turns[n].steps[at].v = "Ran" }
                    if ch2.turns[n].steps[at].m == nil { ch2.turns[n].steps[at].m = fmtSeconds((s * 10).rounded() / 10) }
                    ch2.recomputePreview(computerName: compName)
                    recomputePresence()
                    appendSpan(chatId, Span(kind: st.k.rawValue, start: t0, end: t0 + s, label: "\(st.v) \(st.o)"))
                case .answer(let blocks):
                    ch.turns[n].a += blocks
                    ch.recomputePreview(computerName: compName)
                case .ask(let ask):
                    if ch.alwaysAllow { continue }
                    ch.turns[n].ask = ask
                    ch.st = .approval
                    running.remove(chatId)
                    ch.recomputePreview(computerName: compName)
                    recomputePresence()
                    notify("\(ch.agent.name) needs you", ask.cmd, needsMe: true)
                    LiveActivities.sync(self)
                    return
                }
            }
            guard let ch = chat(chatId), !ch.turns.isEmpty else { return }
            let n = ch.turns.count - 1
            ch.turns[n].worked = (elapsed(ch.turns[n]) * 10).rounded() / 10
            ch.turns[n].live = nil
            ch.st = .done
            ch.tm = nowLabel
            running.remove(chatId)
            ch.recomputePreview(computerName: computer(ch.c)?.name)
            recomputePresence()
            notify("\(ch.agent.name) finished", ch.t, needsMe: false)
            LiveActivities.sync(self)
        }
    }

    private func appendSpan(_ chatId: String, _ s: Span) {
        guard let ch = chat(chatId), !ch.turns.isEmpty else { return }
        ch.turns[ch.turns.count - 1].tl.append(s)
    }

    private func genericScript(_ ch: ChatModel, text: String) -> [Sim] {
        let c = computer(ch.c)
        let folder = ch.f.flatMap { node(ch.c, $0.split(separator: "/").map(String.init)) }
        let kids = folder?.kids ?? rootFolders(ch.c)
        let files = kids.filter { !$0.isFolder }.count, dirs = kids.filter(\.isFolder).count
        let listing = kids.map { $0.isFolder ? "\($0.n)/" : $0.n }.joined(separator: "\n")
        return [
            .think(1.4),
            .step(Step(k: .explore, v: "Listed", o: "/" + (ch.f ?? "~")), 0.5),
            .step(Step(k: .run, v: "Ran", o: "ls", out: listing.isEmpty ? "(empty)" : listing), 0.9),
            .think(1.2),
            .answer([
                Block(t: "p", text: "收到：「\(text)」"),
                Block(t: "p", text: "我在 **\(c?.name ?? "")** 的 `\(ch.folderName)` 里看了一下：\(files) 个文件、\(dirs) 个文件夹。接下来从哪个开始？"),
            ]),
        ]
    }

    /// The sample's working chat finishes its build; Codex keeps waiting for you.
    private func startSampleWork() {
        for ch in allChats where ch.st == .working {
            let n = ch.turns.count - 1
            let total = ch.turns[n].total ?? 60
            ch.turns[n].startedAt = Date.now.addingTimeInterval(-total)
            let id = ch.id
            running.insert(id)
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(14))
                guard let ch = self.chat(id), ch.st == .working, !ch.turns.isEmpty else { return }
                let n = ch.turns.count - 1
                if let s = ch.turns[n].steps.lastIndex(where: { $0.live == true }) {
                    ch.turns[n].steps[s].live = false
                    ch.turns[n].steps[s].v = "Ran"
                    ch.turns[n].steps[s].m = "\(Int(self.elapsed(ch.turns[n]) - 24)) s"
                    ch.turns[n].steps[s].out = "vite v6.0.3 building for production…\n✓ 38 modules transformed.\ndist/index.html   1.2 kB\n✓ built in 2.1 s"
                    ch.recomputePreview(computerName: self.computer(ch.c)?.name)
                    self.recomputePresence()
                }
                self.run(id, [
                    .think(3),
                    .answer([Block(t: "p", text: "网页做好了：`健身/我的健身.html` 现在按周画出训练量，最近 8 周从 **40 kg** 涨到 **82 kg**。打开 Files 里的这个文件就能看。")]),
                ])
            }
        }
    }

    // MARK: computers

    func wake(_ cid: String) {
        guard let i = cidx(cid), computers[i].status == .asleep else { return }
        computers[i].status = .waking
        recomputePresence()
        Task {
            try? await Task.sleep(for: .seconds(6))
            if let i = cidx(cid) { computers[i].status = .running; recomputePresence() }
        }
    }
    func sleep(_ cid: String) {
        if let i = cidx(cid), computers[i].isCloud { computers[i].status = .asleep; recomputePresence() }
    }
    func restart(_ cid: String) {
        guard let i = cidx(cid) else { return }
        computers[i].status = .restarting
        recomputePresence()
        for ch in chats(on: cid) where ch.st == .working { stop(ch.id) }
        Task {
            try? await Task.sleep(for: .seconds(4))
            if let i = cidx(cid) { computers[i].status = .running; recomputePresence() }
        }
    }
    func renameComputer(_ cid: String, to name: String) {
        if let i = cidx(cid), !name.isEmpty { computers[i].name = name; recomputePresence() }
    }
    func setLook(_ cid: String, shape: String, color: String) {
        guard let i = cidx(cid) else { return }
        computers[i].shape = shape
        computers[i].color = color
    }
    func setSleepAfter(_ cid: String, _ v: String) { if let i = cidx(cid) { computers[i].sleepAfter = v } }
    func deleteComputer(_ cid: String) {
        computers.removeAll { $0.id == cid }
        removeChats { $0.c == cid }
        path.removeAll { r in
            switch r {
            case .computer(let c), .computerDetails(let c), .folder(let c, _), .file(let c, _), .commit(let c, _), .diff(let c, _, _), .terminal(let c, _): c == cid
            default: false
            }
        }
        recomputePresence()
    }

    @discardableResult
    func createComputer(name: String, shape: String, color: String, size: String, region: String) -> String {
        let id = nextId("m")
        computers.append(Computer(id: id, name: name, shape: shape, color: color, kind: "cloud", status: .creating,
                                  size: size, region: region, hw: nil, seen: nil, folders: ["workspace"]))
        fs[id] = [FileNode(n: "workspace", d: "Now", sz: nil, kids: [])]
        createProgress[id] = 0
        recomputePresence()
        Task { @MainActor in
            for p in stride(from: 0.1, through: 1.0, by: 0.1) {
                try? await Task.sleep(for: .milliseconds(650))
                self.createProgress[id] = p
            }
            if let i = self.cidx(id) { self.computers[i].status = .running; self.recomputePresence() }
            self.createProgress[id] = nil
        }
        return id
    }

    func restore(_ cid: String, _ commitId: String) {
        guard let c = commits[cid]?.first(where: { $0.id == commitId }) else { return }
        let undo = Commit(id: nextId("r"), day: "Today", tm: nowLabel, a: "you", msg: "Restore “\(c.msg)”", chat: nil,
                          files: c.files.map { FileChange(st: "M", path: $0.path, add: $0.del, del: $0.add) })
        commits[cid, default: []].insert(undo, at: 0)
    }

    func diff(for path: String, add: Int, del: Int) -> [DiffLine] { diffs[path] ?? DiffLine.generic(path: path, add: add, del: del) }

    // MARK: terminal

    func runTerminal(_ cid: String, folder: String?, _ line: String) {
        let prompt = "\(computer(cid)?.name.lowercased().replacingOccurrences(of: " ", with: "-") ?? "pc") \(folder ?? "~") $ \(line)"
        var out: [String] = [prompt]
        let kids = folder.flatMap { node(cid, $0.split(separator: "/").map(String.init))?.kids } ?? rootFolders(cid)
        let parts = line.split(separator: " ").map(String.init)
        switch parts.first ?? "" {
        case "": break
        case "ls": out += [kids.map { $0.isFolder ? "\($0.n)/" : $0.n }.joined(separator: "  ")]
        case "pwd": out += ["/" + (folder ?? "home")]
        case "whoami": out += [user.name.lowercased()]
        case "date": out += [Date.now.formatted()]
        case "echo": out += [parts.dropFirst().joined(separator: " ")]
        case "git":
            out += parts.dropFirst().first == "log"
                ? (commits[cid] ?? []).prefix(5).map { "\($0.id)  \($0.msg)" }
                : ["On branch main", "nothing to commit, working tree clean"]
        case "clear": terminal[cid] = []; return
        case "help": out += ["ls  pwd  cd  echo  git status  git log  date  whoami  clear"]
        default: out += ["\(parts[0]): command not found"]
        }
        terminal[cid, default: []] += out
    }

    // MARK: account

    func signOut() {
        guard let core else { signedIn = false; path = []; return }
        core.signOut()
    }
    func signIn() {
        guard let core else { signedIn = true; return }
        core.signIn()
    }
    /// The sign-in page was closed before it finished.
    func cancelSignIn() {
        signInURL = nil
        core?.cancelSignIn()
    }

    // MARK: notifications

    func notifyDone(_ ch: ChatModel) { notify("\(ch.agent.name) finished", ch.t, needsMe: false) }
    func notifyNeedsYou(_ ch: ChatModel) { notify("\(ch.agent.name) needs you", ch.turns.last?.ask?.cmd ?? ch.t, needsMe: true) }

    private func notify(_ title: String, _ body: String, needsMe: Bool) {
        guard needsMe ? notifyNeedsMe : notifyFinish else { return }
        guard UIApplication.shared.applicationState != .active else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }
}
