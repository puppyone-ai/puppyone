import Foundation

/// Static Hall-of-Fame computer shape & palette catalog bundled with the app.
struct ShapeCatalog {
    var shapes: [String: ShapeInfo]
    var shapeOrder: [String]
    var pickerOrder: [String]
    var quietColors: [String]

    static func load() -> ShapeCatalog {
        let d = SampleData.load()
        return ShapeCatalog(shapes: d.shapes, shapeOrder: d.shapeOrder, pickerOrder: d.pickerOrder, quietColors: d.quietColors)
    }
}

/// Reuses converted `Turn` values across refreshes whenever a `TurnInfo` is unchanged,
/// and keeps the first display time of each outgoing submission by its Client ID.
struct TurnCache {
    private var infoById: [String: TurnInfo] = [:]
    private var turnById: [String: Turn] = [:]
    private var pendingTurnId: String?
    private var pendingStartedAt: Date?

    mutating func merge(
        turns rawTurns: [TurnInfo],
        outgoing: OutgoingInfo?,
        approval: ApprovalInfo?,
        now: () -> Date = { .now },
        convert: (TurnInfo) -> Turn = { Turn(core: $0) }
    ) -> [Turn] {
        var result: [Turn] = []
        result.reserveCapacity(rawTurns.count + 1)
        var nextInfo: [String: TurnInfo] = [:]
        var nextTurn: [String: Turn] = [:]

        for raw in rawTurns {
            let converted: Turn
            if infoById[raw.id] == raw, let cached = turnById[raw.id] {
                converted = cached
            } else {
                converted = convert(raw)
            }
            nextInfo[raw.id] = raw
            nextTurn[raw.id] = converted
            result.append(converted)
        }
        infoById = nextInfo
        turnById = nextTurn

        // Cache only undecorated turns. An approval-only patch may add, move
        // or retire a card without changing any of the underlying rows.
        if let a = approval, let owner = result.firstIndex(where: { $0.id == a.turnId }) {
            result[owner].ask = Ask(
                cmd: a.command ?? a.title,
                d: a.reason ?? a.cwd.map { "In \($0)" } ?? a.title,
                actions: ApprovalActions(once: a.canAllowOnce, always: a.canAllowAlways,
                                         deny: a.canDeny, resolving: a.resolving)
            )
        }
        if let outgoing {
            if pendingTurnId != outgoing.id {
                pendingTurnId = outgoing.id
                pendingStartedAt = now()
            }
            var row = Turn(u: outgoing.prompt, startedAt: pendingStartedAt)
            row.id = outgoing.id
            row.delivery = outgoing.delivery
            row.retryId = outgoing.retryId
            result.append(row)
        } else {
            pendingTurnId = nil
            pendingStartedAt = nil
        }
        return result
    }
}

extension Computer {
    init(_ v: ComputerInfo) {
        self.init(
            id: v.id,
            name: v.name,
            shape: v.shape,
            color: v.color,
            kind: v.kind == .cloud ? "cloud" : "local",
            status: .unknown,
            size: nil,
            region: nil,
            hw: nil,
            seen: nil,
            folders: []
        )
        switch v.compute {
        case .unknown: status = .unknown
        case .running: status = .running
        case .asleep: status = .asleep
        case .waking: status = .waking
        case .notCreated: status = .notCreated
        case .pausing: status = .pausing
        case .retained: status = .retained
        }
        computeIssue = v.computeIssue
        organizationId = v.spaceId
        space = v.spaceName
        updated = v.updatedMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }
}

extension Chat {
    init(_ v: SessionInfo) {
        let updated = Chat.parseDate(v.updatedAt)
        self.init(
            id: v.id,
            c: v.computerId,
            f: nil,
            a: AgentKind(cloudId: v.agentId).rawValue,
            model: nil,
            t: v.title,
            tm: updated.map(Chat.compactTime) ?? "",
            st: v.summaryState,
            turns: []
        )
        self.updated = updated
        owner = v.ownerName
        shared = v.shared
    }

    private static let iso = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
    private static let isoPlain = Date.ISO8601FormatStyle(includingFractionalSeconds: false)
    static func parseDate(_ s: String) -> Date? {
        (try? iso.parse(s)) ?? (try? isoPlain.parse(s))
    }

    /// As the desktop sidebar says it: "Now", "5m ago", "4h ago", "Yesterday", "3d ago", then a date.
    static func compactTime(_ date: Date) -> String {
        let secs = max(0, Date.now.timeIntervalSince(date))
        if secs < 60 { return String(localized: "Now") }
        if secs < 604_800 {
            if Calendar.current.isDateInYesterday(date) { return String(localized: "Yesterday") }
            let f = RelativeDateTimeFormatter()
            f.unitsStyle = .abbreviated
            return f.localizedString(for: date, relativeTo: .now)
        }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}

extension Turn {
    init(core t: TurnInfo) {
        self.init(
            u: t.prompt,
            steps: t.steps.map { Step(core: $0) },
            a: [],
            mdBlocks: t.answerBlocks,
            tl: [],
            startedAt: t.running ? t.startedAtMs.map { Date(timeIntervalSince1970: $0 / 1000) } ?? .now : nil
        )
        id = t.id
        queued = t.queued
        live = t.running ? "working" : nil
        answerText = t.answer
        status = t.status
        worked = t.running ? nil : t.durationMs.map { ($0 / 100).rounded() / 10 }
    }
}

extension Step {
    init(core s: StepInfo) {
        let kind: StepKind = switch s.kind {
        case .think, .wait: .think
        case .explore: .explore
        case .run: .run
        case .edit: .edit
        }
        let label = s.kind == .think ? String(localized: "Thought") : s.label
        let object = s.kind == .think ? (s.summary.split(separator: "\n").first.map(String.init) ?? "") : s.summary
        self.init(
            k: kind,
            v: label,
            o: object,
            m: s.failed ? String(localized: "Failed") : s.durationMs.map { fmtSeconds(($0 / 100).rounded() / 10) },
            list: s.items.isEmpty ? nil : s.items,
            out: s.output.isEmpty ? (s.kind == .think && !s.summary.isEmpty ? s.summary : nil) : s.output,
            failed: s.failed,
            live: s.running
        )
        id = s.id
    }
}

extension MobileError {
    var text: String {
        switch self {
        case .Configuration: String(localized: "This build has no account service.")
        case .SecureStorage: String(localized: "No secure storage for the sign-in on this device.")
        case .Failed(let reason), .DirectoryDenied(let reason), .Creation(_, let reason): reason
        }
    }
}
