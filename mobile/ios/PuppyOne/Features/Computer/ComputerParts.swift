import SwiftUI

// The parts of a computer's page (v6): the title (the computer and its name with ⌄, tap to see the others), the
// other computers that show above the page, the icon tabs at the bottom, the count of what waits elsewhere, its
// chats (two lines each), and what an empty computer says.

extension ComputerTab {
    var symbol: String {
        switch self {
        case .chats: "bubble.left.and.bubble.right"
        case .files: "folder"
        case .screen: "display"
        }
    }

    var title: String {
        switch self {
        case .chats: String(localized: "Chats")
        case .files: String(localized: "Files")
        case .screen: String(localized: "Screen")
        }
    }

    /// Phones see cloud computers' screens only, so your own computer is its chats and files.
    static func tabs(for c: Computer) -> [ComputerTab] { c.isCloud ? allCases : [.chats, .files] }
}

/// The title: this computer, its name with ⌄ (tap: the other computers above the page) and, when it is asleep,
/// offline or starting, that in grey under it.
struct ComputerTitle: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var othersShown: Bool
    var canSwitch: Bool
    var toggle: () -> Void

    var body: some View {
        let p = store.directory.presence[c.id] ?? .empty
        let quiet = [.asleep, .off, .boot].contains(p.tone)
        Button(action: toggle) {
            VStack(spacing: 0) {
                HStack(spacing: 7) {
                    BigComputer(c, size: 22, face: .plain, badge: false)
                    Text(c.name).font(PO.headline).foregroundStyle(PO.ink).lineLimit(1)
                    if canSwitch {
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold)).foregroundStyle(PO.subtle)
                            .rotationEffect(.degrees(othersShown ? 180 : 0))
                    }
                }
                if quiet {
                    Text(p.short).font(.caption).foregroundStyle(PO.subtle).lineLimit(1)
                }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!canSwitch)
        .accessibilityLabel(c.name)
        .accessibilityValue(quiet ? p.short : "")
        .accessibilityHint(canSwitch ? String(localized: "Shows your other computers") : "")
        .accessibilityIdentifier("computer-switch")
    }
}

/// Every computer in a row above the page, this one lit, an amber dot on those that wait for you; tap one to go
/// there. With `createComputer`, a New place comes last.
struct ComputerSwitcher: View {
    @Environment(AppStore.self) private var store
    var current: String
    var pick: (String) -> Void
    static let newComputer = "+new"

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                HStack(spacing: 4) {
                    ForEach(store.directory.computers) { item($0) }
                    if store.capabilities.createComputer { newItem }
                }
                .padding(.horizontal, 12)
            }
            .scrollIndicators(.hidden)
            .onAppear { proxy.scrollTo(current, anchor: .center) }
        }
        .padding(.top, 4)
    }

    private func item(_ c: Computer) -> some View {
        let here = c.id == current
        let waits = store.directory.presence[c.id]?.tone == .need
        return Button { pick(c.id) } label: {
            VStack(spacing: 6) {
                BigComputer(c, size: 40, face: .plain, badge: false)
                    .overlay(alignment: .topTrailing) {
                        if waits {
                            Circle().fill(PO.amber).frame(width: 8, height: 8)
                                .background(Circle().fill(PO.canvas).padding(-1.5))
                                .offset(x: 3, y: -1)
                        }
                    }
                Text(c.name).font(.footnote.weight(.medium)).foregroundStyle(here ? PO.ink : PO.muted).lineLimit(1)
            }
            .padding(.horizontal, 4)
            .frame(width: 80, height: 88)
            .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(here ? PO.surface : .clear))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(here ? PO.edge : .clear, lineWidth: 1))
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
        .id(c.id)
        .accessibilityLabel(c.name)
        .accessibilityValue(waits ? String(localized: "Needs you") : "")
        .accessibilityAddTraits(here ? .isSelected : [])
        .accessibilityIdentifier("switch-\(c.id)")
    }

    private var newItem: some View {
        Button { pick(Self.newComputer) } label: {
            VStack(spacing: 6) {
                PlusMark(size: 20).frame(width: 40, height: 40)
                Text("New").font(.footnote.weight(.medium)).foregroundStyle(PO.muted)
            }
            .frame(width: 80, height: 88)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("New Cloud Computer")
        .accessibilityIdentifier("switch-new")
    }
}

/// The computer's views as tabs at the bottom (v6): icons only, the one showing in a small pill; no bar around them.
struct ComputerTabBar: View {
    var tabs: [ComputerTab]
    var selection: ComputerTab
    var select: (ComputerTab) -> Void

    var body: some View {
        HStack(spacing: 24) {
            ForEach(tabs, id: \.self) { t in
                let on = t == selection
                Button { select(t) } label: {
                    Image(systemName: t.symbol).font(.system(size: 19, weight: on ? .semibold : .regular))
                        .foregroundStyle(on ? PO.ink : PO.subtle)
                        .frame(width: 64, height: 32)
                        .background(Capsule().fill(on ? PO.selected : .clear))
                        .frame(height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(t.title)
                .accessibilityIdentifier("tab-\(t.rawValue)")
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityShowsLargeContentViewer { Label(t.title, systemImage: t.symbol) }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 4)
    }
}

/// Beside Back: how many chats wait for you on the other computers (Back to Home shows them all).
struct AsksBadge: View {
    var count: Int

    var body: some View {
        Text("\(count)").font(.system(size: 13, weight: .bold)).monospacedDigit().foregroundStyle(.white)
            .padding(.horizontal, 6).frame(minWidth: 20, minHeight: 20)
            .background(Capsule().fill(PO.amber))
    }
}

/// A computer's chats, flat: two lines each (the title; who and when, or what it is doing), no lines between them.
/// None yet: a greeting and things to try.
struct ComputerChatList: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var suggest: (String) -> Void

    var body: some View {
        let chats = store.directory.chats(on: c.id)
        if chats.isEmpty {
            ComputerGreeting(c: c, suggest: suggest)
        } else {
            LazyVStack(spacing: 0) {
                ForEach(chats, id: \.id) { ch in
                    NavigationLink(value: Route.chat(ch.id)) {
                        ComputerChatRow(chat: ch, dim: c.status == .offline)
                    }
                    .buttonStyle(FlatRowStyle())
                    .accessibilityIdentifier("chat-\(ch.id)")
                    .contextMenu {
                        if store.capabilities.chatEdits {
                            Button(role: .destructive) { store.deleteChat(ch.id) } label: { Label("Delete", systemImage: "trash") }
                        }
                    }
                }
            }
            .padding(.top, 6)
        }
    }
}

/// A chat on a computer's page: who works on it; its title (bold while it waits for you); under it, the Agent and
/// when it last moved, "working", or in amber "needs you"; on the right a ring while it works, Review when it asks.
private struct ComputerChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChatRow#\(chat.id)")
        #endif
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 22).opacity(dim ? 0.5 : 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(chat.t).font(PO.text).fontWeight(chat.st == .approval ? .semibold : .regular)
                    .foregroundStyle(dim ? PO.muted : PO.ink).lineLimit(1)
                HStack(spacing: 6) {
                    if chat.st == .approval { WaitingDot(size: 6) }
                    Text(second).lineLimit(1)
                }
                .font(PO.note)
                .foregroundStyle(chat.st == .approval ? PO.amber : PO.subtle)
            }
            Spacer(minLength: 8)
            switch chat.st {
            case .working: Ring().frame(width: 16)
            case .approval:
                Text("Review").font(PO.note.weight(.semibold)).foregroundStyle(PO.ink)
                    .padding(.horizontal, 12).frame(height: 32)
                    .background(Capsule().fill(PO.surface2))
            default: EmptyView()
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 62)
        .contentShape(Rectangle())
    }

    private var second: String {
        switch chat.st {
        case .working: String(localized: "\(chat.agent.name) · working")
        case .approval: String(localized: "\(chat.agent.name) · needs you")
        case .queued: String(localized: "\(chat.agent.name) · waiting")
        default: chat.tm.isEmpty ? chat.agent.name : "\(chat.agent.name) · \(chat.tm)"
        }
    }
}

/// A computer without chats: the computer, a line in ink and one in grey, then things to try (Codex's stacked card;
/// tap puts it in the box, swipe for the next).
struct ComputerGreeting: View {
    var c: Computer
    var suggest: (String) -> Void
    @State private var turn = 0

    static let tries = [String(localized: "Make a one-page site about my project"),
                        String(localized: "Tidy up a folder of downloads"),
                        String(localized: "Write a script that runs every night")]

    var body: some View {
        VStack(spacing: 0) {
            BigComputer(c, size: 68).padding(.bottom, 18)
            Text("\(c.name) is ready").foregroundStyle(PO.ink)
            Text("What should it work on?").foregroundStyle(PO.subtle)
            StackedCard(depth: Self.tries.count - 1) {
                HStack(spacing: 14) {
                    Image(systemName: "sparkles").font(.system(size: 19)).foregroundStyle(PO.ink)
                        .frame(width: 46, height: 46)
                        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.surface2))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(Self.tries[turn % Self.tries.count]).font(PO.text.weight(.bold)).foregroundStyle(PO.ink).lineLimit(1)
                        Text("Tap to put it in the box").font(PO.note).foregroundStyle(PO.muted).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
            }
            .padding(.top, 26)
            .contentShape(Rectangle())
            .onTapGesture { suggest(Self.tries[turn % Self.tries.count]) }
            .gesture(DragGesture(minimumDistance: 20).onEnded { g in
                if abs(g.translation.width) > 40 { withAnimation(.snappy) { turn += g.translation.width < 0 ? 1 : Self.tries.count - 1 } }
            })
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction(named: "Next") { turn += 1 }
            .accessibilityIdentifier("try")
        }
        .font(PO.hero)
        .multilineTextAlignment(.center)
        .padding(.horizontal, 16)
        .padding(.top, 90)
    }
}

/// Codex's card: a panel with a 1 pt edge; with `depth`, the next ones peek out under it.
struct StackedCard<Content: View>: View {
    var depth = 0
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(.horizontal, 14).padding(.vertical, 12)
            .frame(minHeight: 76)
            .background(panel(0))
            .background(alignment: .bottom) {
                ZStack(alignment: .bottom) {
                    if depth > 1 { panel(2).padding(.horizontal, 20).frame(height: 30).offset(y: 15) }
                    if depth > 0 { panel(1).padding(.horizontal, 10).frame(height: 30).offset(y: 8) }
                }
            }
            .padding(.bottom, depth > 1 ? 15 : depth > 0 ? 8 : 0)
    }

    private func panel(_ level: Int) -> some View {
        RoundedRectangle(cornerRadius: 24, style: .continuous).fill(PO.surface)
            .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
            .brightness(level == 0 ? 0 : level == 1 ? -0.04 : -0.08)
    }
}

/// The place for a new computer: a plain plus, thinner than the computers beside it.
struct PlusMark: View {
    var size: CGFloat = 18
    var weight: CGFloat = 1.6

    var body: some View {
        Path { p in
            let a = size * 0.14, m = size / 2
            p.move(to: CGPoint(x: m, y: a))
            p.addLine(to: CGPoint(x: m, y: size - a))
            p.move(to: CGPoint(x: a, y: m))
            p.addLine(to: CGPoint(x: size - a, y: m))
        }
        .stroke(PO.muted, style: StrokeStyle(lineWidth: weight, lineCap: .round))
        .frame(width: size, height: size)
    }
}
