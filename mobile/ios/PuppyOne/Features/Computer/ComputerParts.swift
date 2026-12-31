import SwiftUI

// The parts of a computer's page (v6): the title (the computer and its name with ⌄, tap to see the others), the
// other computers that show above the page, the icon tabs at the bottom, the count of what waits elsewhere, its
// chats, and what an empty computer says.

extension ComputerTab {
    var glyph: TabGlyphKind {
        switch self {
        case .chats: .chats
        case .files: .files
        case .screen: .screen
        }
    }

    var symbol: String {
        switch self {
        case .chats: "bubble.left"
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

    /// Screen access belongs to the machine, not its shared paths.
    static func tabs(for c: Computer) -> [ComputerTab] { c.hasScreenRoute ? allCases : [.chats, .files] }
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
        .accessibilityHint(canSwitch ? (othersShown ? String(localized: "Hide other computers") : String(localized: "Show other computers")) : "")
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

/// Beside Back: how many chats wait for you on the other computers (Back to Home shows them all).
struct AsksBadge: View {
    var count: Int

    var body: some View {
        Text("\(count)").font(.system(size: 13, weight: .bold)).monospacedDigit().foregroundStyle(.white)
            .padding(.horizontal, 6).frame(minWidth: 20, minHeight: 20)
            .background(Capsule().fill(PO.amber))
    }
}

/// The top strip doubles as the first chat heading. Later projects share its typography and insets.
struct ComputerChatList: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var folder: String?
    var refreshID: Int
    var pickFolder: (String) -> Void
    var suggest: (String) -> Void

    private func chatAccessibilityID(_ chat: ChatModel) -> String {
        #if DEBUG
        // Stable selectors for the bundled sample's UI tests, independent of navigation identity.
        if c.target == nil, c.isPersonalComputer, let folder = chat.f, let session = chat.sessionId {
            return "chat-\(c.id):\(folder):\(session)"
        }
        #endif
        return "chat-\(chat.id)"
    }

    var body: some View {
        let groups = store.directory.groups(on: c, history: false)
        let empty = groups.allSatisfy { $0.chats.isEmpty }
        let layout = ChatListLayout(c, groups: groups, folder: folder)
        TabStrip(tab: .chats, section: layout.heading(for: layout.groups.first, on: c)) {
            if layout.showFolderPicker {
                ChatFolderPicker(c: c, folder: folder, pickFolder: pickFolder)
            }
        }
        .task(id: c.id) { store.loadMissingCloudHistory(on: c) }
        if c.isPersonalComputer && c.canStartChat {
            PersonalChatHistory(computer: c, refreshID: refreshID, empty: empty,
                                canStart: c.canSend(in: folder), suggest: suggest)
        } else if empty {
            if c.isPersonalComputer {
                Notice(title: c.paused ? "Access paused" : c.status == .offline ? "Computer offline" : "No Agent access",
                       text: c.status.isUp ? "Allow Agents in a shared folder on \(c.name). Screen sharing is separate." : nil)
            } else if store.directory.loadingSessions.contains(c.id) {
                Ring().frame(maxWidth: .infinity, minHeight: 44).accessibilityLabel("Loading chats")
            } else if c.canSend(in: folder) { ComputerGreeting(c: c, suggest: suggest) }
        }
        if !empty {
            VStack(alignment: .leading, spacing: 0) {
                LazyVStack(spacing: 0) {
                    ForEach(layout.groups) { group in
                        if group.id != layout.groups.first?.id, let heading = layout.heading(for: group, on: c) {
                            TabStrip(tab: .chats, section: heading) { EmptyView() }
                        }
                        ForEach(group.chats, id: \.id) { ch in
                            NavigationLink(value: Route.chat(ch.id)) {
                                ComputerChatRow(chat: ch, dim: c.status == .offline)
                            }
                            .buttonStyle(FlatRowStyle())
                            .accessibilityIdentifier(chatAccessibilityID(ch))
                            .contextMenu {
                                if store.capabilities.chatEdits {
                                    Button(role: .destructive) { store.deleteChat(ch.id) } label: { Label("Delete", systemImage: "trash") }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Selecting a destination for the draft does not filter the visible conversations.
private struct ChatFolderPicker: View {
    var c: Computer
    var folder: String?
    var pickFolder: (String) -> Void

    var body: some View {
        let name = folder.map(c.label(for:))
        Menu {
            ForEach(c.folders, id: \.self) { id in
                Button { pickFolder(id) } label: {
                    if id == folder { Label(c.label(for: id), systemImage: "checkmark") }
                    else { Text(c.label(for: id)) }
                }
            }
        } label: {
            HStack(spacing: 5) {
                Text(name.map { String(localized: "New in \($0)") } ?? String(localized: "Choose folder"))
                    .lineLimit(1).truncationMode(.middle)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
            }
            .foregroundStyle(PO.muted)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .accessibilityLabel(name ?? String(localized: "Choose folder"))
        .accessibilityHint("Choose where a new chat starts")
        .accessibilityIdentifier("chats-folder")
    }
}

/// Keep the title and right-aligned time on one baseline. VoiceOver also names the Agent.
private struct ComputerChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChatRow#\(chat.id)")
        #endif
        ComputerListRow(title: Text(chat.t).fontWeight(chat.st == .approval ? .semibold : .regular)) {
            AgentMark(kind: chat.agent, size: 20, role: .navigation).opacity(dim ? 0.5 : 1)
        } trailing: {
            trailing
        }
        .foregroundStyle(dim ? PO.muted : PO.ink)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(chat.t)
        .accessibilityValue(second)
    }

    @ViewBuilder private var trailing: some View {
        switch chat.st {
        case .working: Ring().frame(width: 16)
        case .approval:
            Text("Review").font(PO.note.weight(.semibold)).foregroundStyle(PO.ink)
                .padding(.horizontal, 12).frame(height: 32)
                .background(Capsule().fill(PO.surface2))
        case .queued: Text("Waiting")
        default:
            Text(ChatListLayout.timestamp(chat.updated, fallback: chat.tm))
        }
    }

    private var second: String {
        switch chat.st {
        case .working: String(localized: "\(chat.agent.name) is working")
        case .approval: String(localized: "\(chat.agent.name) needs you")
        case .queued: String(localized: "\(chat.agent.name) · waiting")
        default: chat.tm.isEmpty ? chat.agent.name : "\(chat.agent.name) · \(chat.tm)"
        }
    }
}

/// A computer without chats: standing on the Hall of Fame's dot-grid stage, a line in ink and one in grey, then
/// things to try (stacked card; tap puts it in the box, swipe for the next).
struct ComputerGreeting: View {
    var c: Computer
    var suggest: (String) -> Void
    @State private var turn = 0

    static let tries = [String(localized: "Make a one-page site about my project"),
                        String(localized: "Tidy up a folder of downloads"),
                        String(localized: "Write a script that runs every night")]

    var body: some View {
        VStack(spacing: 0) {
            StageBackdrop {
                BigComputer(c, size: 104, badge: false)
            }
            .padding(.bottom, 14)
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
        .padding(.top, 52)
    }
}
