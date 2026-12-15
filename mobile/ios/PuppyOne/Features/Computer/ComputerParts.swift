import SwiftUI

// The parts of a computer's page: its header (the computer, its name with ⌄, what it is doing), the other
// computers that show above it, the tabs at the bottom, the count of what waits elsewhere, and its chats.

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

/// The computer, its name and what it is doing. The computer opens its screen (its files, on your own computer);
/// the name, with a ⌄ after it, shows the other computers above the page.
struct ComputerHeader: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var othersShown: Bool
    var canSwitch: Bool
    var toggleOthers: () -> Void
    var openFace: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            Button(action: openFace) { BigComputer(c, size: 56) }
                .buttonStyle(.plain)
                .accessibilityLabel(c.isCloud ? "\(c.name)’s screen" : "\(c.name)’s files")
            VStack(alignment: .leading, spacing: 1) {
                Button(action: toggleOthers) {
                    HStack(spacing: 6) {
                        Text(c.name).font(PO.title).foregroundStyle(PO.ink).lineLimit(1).minimumScaleFactor(0.8)
                        if canSwitch {
                            Image(systemName: "chevron.down").font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(PO.subtle)
                                .rotationEffect(.degrees(othersShown ? 180 : 0))
                        }
                    }
                    // A 44 pt target that keeps the line its own height.
                    .padding(.vertical, 9)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.vertical, -9)
                .disabled(!canSwitch)
                .accessibilityLabel(c.name)
                .accessibilityHint(canSwitch ? String(localized: "Shows your other computers") : "")
                .accessibilityIdentifier("computer-switch")
                if let p = store.directory.presence[c.id], !p.text.isEmpty {
                    PresenceLine(p: p).font(PO.text)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 20)
        .padding(.top, 14)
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
            .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(here ? PO.control : .clear))
            .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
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

/// The computer's views as tabs at the bottom, in floating glass: icon over name, the one showing in a light fill.
struct ComputerTabBar: View {
    var tabs: [ComputerTab]
    var selection: ComputerTab
    var select: (ComputerTab) -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(tabs, id: \.self) { t in
                let on = t == selection
                Button { select(t) } label: {
                    VStack(spacing: 3) {
                        Image(systemName: t.symbol).font(.system(size: 19, weight: on ? .semibold : .regular)).frame(height: 24)
                        Text(t.title).font(.system(size: 11, weight: on ? .semibold : .medium))
                    }
                    .foregroundStyle(on ? PO.ink : PO.muted)
                    .frame(maxWidth: .infinity, minHeight: 54)
                    .background(Capsule().fill(on ? PO.control : .clear))
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(t.title)
                .accessibilityIdentifier("tab-\(t.rawValue)")
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityShowsLargeContentViewer()
            }
        }
        .padding(4)
        .glassEffect(.regular.interactive(), in: .capsule)
        .padding(.horizontal, 20)
        .padding(.bottom, 2)
    }
}

/// Beside Back: how many chats wait for you on the other computers (Back to Home shows them all).
struct AsksBadge: View {
    var count: Int

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(PO.amber).frame(width: 7, height: 7)
            Text("\(count)").font(.system(size: 15, weight: .semibold)).monospacedDigit().foregroundStyle(PO.ink)
        }
        .padding(.horizontal, 2)
    }
}

/// A computer's chats, flat, as desktop's sidebar lists them: no card, no lines between them.
struct ComputerChatList: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        let chats = store.directory.chats(on: c.id)
        if chats.isEmpty {
            VStack(spacing: 2) {
                Text("No chats on \(c.name) yet").foregroundStyle(PO.ink)
                Text("Type below to start one.").foregroundStyle(PO.subtle)
            }
            .font(PO.text)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 32).padding(.top, 64)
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
            .padding(.top, 20)
        }
    }
}

/// A chat on a computer's page, on one line: who works on it, its title (bold while it waits for you), and on
/// the right when it last moved, or a ring while it works, an amber dot when it waits for you.
private struct ComputerChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChatRow#\(chat.id)")
        #endif
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 20).opacity(dim ? 0.5 : 1)
            Text(chat.t).foregroundStyle(dim ? PO.muted : PO.ink).fontWeight(chat.st == .approval ? .semibold : .regular)
                .lineLimit(1)
            Spacer(minLength: 8)
            switch chat.st {
            case .working: Ring().frame(width: 16)
            case .approval: WaitingDot().frame(width: 16)
            case .queued: Text("Waiting").foregroundStyle(PO.subtle)
            default: Text(chat.tm).foregroundStyle(PO.subtle).monospacedDigit()
            }
        }
        .font(PO.text)
        .padding(.horizontal, 12)
        .frame(minHeight: 48)
        .contentShape(Rectangle())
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
