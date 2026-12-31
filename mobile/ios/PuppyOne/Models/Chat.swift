import Foundation

enum StepKind: String, Codable, Sendable { case explore, run, edit, think }

struct Step: Codable, Hashable, Identifiable, Sendable {
    var id = UUID().uuidString
    var k: StepKind
    var v: String              // verb: Read, Ran, Edited…
    var o: String              // object: the file or command
    var m: String?             // meta on the right: time, +/−, exit code
    var list: [String]?        // what "Explored" covered
    var out: String?           // command output
    var failed: Bool?
    var live: Bool?
    var diff: [String?]?       // [computer, commit, path]

    enum CodingKeys: String, CodingKey { case k, v, o, m, list, out, failed, live, diff }
}

struct Block: Codable, Hashable, Sendable {
    var t: String              // p, code, h, note, li
    var text: String
}

struct ApprovalActions: Hashable, Sendable {
    let once: Bool
    let always: Bool
    let deny: Bool
    let resolving: Bool

    func permits(_ choice: Decision) -> Bool {
        guard !resolving else { return false }
        switch choice {
        case .once: return once
        case .always: return always
        case .deny: return deny
        }
    }
}

struct Ask: Codable, Hashable, Sendable {
    var cmd: String
    var d: String
    // Only the bundled sample archive is decoded. Real requests supply their own actions.
    var actions = ApprovalActions(once: true, always: true, deny: true, resolving: false)
    enum CodingKeys: String, CodingKey { case cmd, d }
}

/// [kind, start, end, label, flag]
struct Span: Decodable, Hashable, Sendable {
    var kind: String
    var start: Double
    var end: Double
    var label: String
    var flag: String?
    init(kind: String, start: Double, end: Double, label: String, flag: String? = nil) {
        self.kind = kind
        self.start = start
        self.end = end
        self.label = label
        self.flag = flag
    }
    init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        kind = try c.decode(String.self)
        start = try c.decode(Double.self)
        end = try c.decode(Double.self)
        label = (try? c.decode(String.self)) ?? ""
        flag = try? c.decode(String.self)
    }
}

struct Turn: Decodable, Hashable, Identifiable, Sendable {
    var id = UUID().uuidString
    var u: String
    var worked: Double?
    var live: String?
    var total: Double?
    var steps: [Step]
    var a: [Block]
    /// Core-parsed Markdown AST blocks (`mobile/bridge/src/markdown.rs`).
    var mdBlocks: [MdBlockInfo] = []
    var ask: Ask?
    var tl: [Span]
    var startedAt: Date?
    var queued = false
    var waitingForComputer = false
    var delivery: MessageDelivery?
    var retryId: String?
    var attachments: [String] = []
    /// The answer as the Agent wrote it (Markdown), for Copy and Share. The sample keeps only blocks.
    var answerText: String?
    /// How the turn ended, as the Cloud says it: `completed`, `failed`, `stopped`, …
    var status: String?

    enum CodingKeys: String, CodingKey { case u, worked, live, total, steps, a, ask, tl }
    init(u: String, steps: [Step] = [], a: [Block] = [], mdBlocks: [MdBlockInfo] = [], tl: [Span] = [], startedAt: Date? = .now) {
        self.u = u
        self.steps = steps
        self.a = a
        self.mdBlocks = mdBlocks
        self.tl = tl
        self.startedAt = startedAt
    }
}

enum ChatState: String, Codable, Sendable { case done, working, approval, queued, draft }

/// Where a message on its way out waits before the Agent has it: the computer waking, then its Host answering.
enum Reaching: Sendable, Equatable { case waking, connecting }

struct Chat: Decodable, Identifiable, Hashable {
    var id: String
    var c: String
    var f: String?
    var a: String
    var model: String?
    var effort: String?
    var t: String
    var tm: String
    var st: ChatState
    var turns: [Turn]
    var alwaysAllow = false
    /// The Cloud session behind a chat started on this phone, once it exists.
    var sessionId: String?
    /// The callback identity of the approval the Agent waits on.
    var approvalId: String?
    /// The current session may be read-only due to ownership or capability.
    var readOnly = false
    /// Why the last action failed, as the core says it.
    var error: String?
    var updated: Date?
    /// Who started it, when a teammate did.
    var owner: String?
    /// Visible to the computer's members.
    var shared = false

    var agent: AgentKind { AgentKind(rawValue: a) ?? .puppy }
    var folderName: String { f.map { String($0.split(separator: "/").last ?? "") } ?? "Home folder" }
    enum CodingKeys: String, CodingKey { case id, c, f, a, t, tm, st, turns }
}

extension Turn {
    /// The answer as plain text to copy or share.
    var copyText: String {
        if let answerText, !answerText.isEmpty { return answerText }
        return a.map(\.text).joined(separator: "\n\n")
    }

    var hasAnswer: Bool { !mdBlocks.isEmpty || !a.isEmpty }
}

func fmtSeconds(_ s: Double) -> String {
    if s < 60 { return s.rounded() == s ? "\(Int(s)) s" : String(format: "%.1f s", s) }
    return "\(Int(s) / 60) min \(Int(s.rounded()) % 60) s"
}

func clock(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }

/// How long a turn took, as its line says it: "12 s" under a minute, then "1:58".
func turnTime(_ s: Double) -> String { s < 60 ? "\(Int(s.rounded())) s" : clock(s) }
