import SwiftUI

/// A computer's page. Every computer sits in a row in the bar (this one lit); below, this one with its screen
/// and what it's doing, then its chats. Swipe sideways, or tap another in the row, to go to the next computer.
/// Typing at the bottom starts a new chat right here, so there is no "where does it run" step.
struct ComputerPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.zoomSpace) private var zoom
    let cid: String
    @State private var current: String?
    /// Where the pager is, in pages, as it moves (the wheel in the bar follows it).
    @State private var pos: CGFloat?

    init(cid: String) {
        self.cid = cid
        _current = State(initialValue: cid)
    }

    var body: some View {
        let sel = current ?? cid
        let here = store.computer(sel)
        ScrollView(.horizontal) {
            LazyHStack(spacing: 0) {
                ForEach(store.computers) { c in
                    ComputerChats(c: c)
                        .containerRelativeFrame(.horizontal)
                        .id(c.id)
                }
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.paging)
        .scrollPosition(id: $current)
        .onScrollGeometryChange(for: CGFloat.self) { g in
            g.containerSize.width > 0 ? g.contentOffset.x / g.containerSize.width : 0
        } action: { _, v in pos = v }
        .sensoryFeedback(.selection, trigger: current)
        .scrollIndicators(.hidden)
        .background(Color(.systemGroupedBackground))
        .safeAreaInset(edge: .bottom) {
            if let here {
                ChatStarter(place: Place(cid: here.id, folder: here.folders.first), showPlace: false,
                            placeholder: String(localized: "Message \(here.name)")) { id in
                    store.path.append(.chat(id))
                }
            }
        }
        .navigationTitle(here?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                ComputersCarousel(pos: pos ?? CGFloat(store.computers.firstIndex { $0.id == sel } ?? 0), current: sel) { id in
                    withAnimation(.snappy) { current = id }
                }
            }
        }
        .zoomFrom(sel, in: zoom)
        .overlay {
            if here == nil { ContentUnavailableView("Computer removed", systemImage: "desktopcomputer") }
        }
    }
}

/// One computer's page in the pager: the computer, its name (which opens its menu) and line, Screen and
/// Files beside it, then its chats.
private struct ComputerChats: View {
    @Environment(AppStore.self) private var store
    var c: Computer

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChats")
        #endif
        let chats = store.chats(on: c.id)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                header
                if chats.isEmpty {
                    VStack(spacing: 6) {
                        Text("No chats on \(c.name) yet").font(.headline)
                        Text("Type below to start one. It runs on this computer.").font(.subheadline).foregroundStyle(.secondary)
                    }
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 32).padding(.top, 56)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(chats.enumerated()), id: \.element.id) { i, ch in
                            NavigationLink(value: Route.chat(ch.id)) {
                                ComputerChatRow(chat: ch, dim: c.status == .offline)
                            }
                            .buttonStyle(RowStyle())
                            .contextMenu {
                                if store.capabilities.chatEdits {
                                    Button(role: .destructive) { store.deleteChat(ch.id) } label: { Label("Delete", systemImage: "trash") }
                                }
                            }
                            if i < chats.count - 1 { Divider().padding(.leading, 60) }
                        }
                    }
                    .background(Color(.secondarySystemGroupedBackground))
                    .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
                    .padding(.horizontal, 16)
                }
            }
            .padding(.bottom, 24)
        }
        .scrollIndicators(.hidden)
        .refreshable { store.reload() }
    }

    private var header: some View {
        HStack(spacing: 14) {
            Button { if c.isCloud { open(.screen) } else { open(.files) } } label: {
                BigComputer(c, size: 72)
            }
            .buttonStyle(.plain)
            VStack(alignment: .leading, spacing: 2) {
                // This computer's menu hangs off its name, like a title menu: not in the bar, which is every computer's.
                Menu {
                    Button { open(.files) } label: { Label("Files", systemImage: "folder") }
                    if c.isCloud { Button { open(.screen) } label: { Label("Screen", systemImage: "display") } }
                    Button { open(.history) } label: { Label(c.isCloud ? "History" : "Changes", systemImage: "clock.arrow.circlepath") }
                    Button { open(.settings) } label: { Label("Settings", systemImage: "gearshape") }
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 5) {
                        Text(c.name).font(.system(size: 22, weight: .bold)).lineLimit(1).minimumScaleFactor(0.8)
                        Image(systemName: "chevron.down").font(.system(size: 13, weight: .bold)).foregroundStyle(.secondary)
                    }
                    .foregroundStyle(.primary)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Files, Screen, History and Settings")
                PresenceLine(p: store.presence[c.id] ?? .empty).font(.subheadline)
            }
            .layoutPriority(1)
            Spacer(minLength: 4)
            GlassEffectContainer(spacing: 6) {
                HStack(spacing: 6) {
                    if c.isCloud { GlassCircle(symbol: "display", label: "Screen", size: 40) { open(.screen) } }
                    GlassCircle(symbol: "folder", label: "Files", size: 40) { open(.files) }
                }
            }
        }
        .padding(.leading, 18).padding(.trailing, 14).padding(.top, 6).padding(.bottom, 18)
    }

    private func open(_ tab: ComputerTab) {
        store.computerTab[c.id] = tab
        store.path.append(.computerDetails(c.id))
    }
}

/// A chat on a computer's page: who works on it, its title, the one line that says where it stands.
private struct ComputerChatRow: View {
    var chat: ChatModel
    var dim = false

    var body: some View {
        #if DEBUG
        let _ = RenderCount.tick("ComputerChatRow#\(chat.id)")
        #endif
        HStack(spacing: 14) {
            AgentMark(kind: chat.agent, size: 30).opacity(dim ? 0.5 : 1)
            VStack(alignment: .leading, spacing: 1) {
                Text(chat.t).font(.body.weight(.medium)).foregroundStyle(dim ? .secondary : .primary).lineLimit(1)
                Text(chat.previewText).font(.subheadline)
                    .foregroundStyle(chat.st == .approval ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            switch chat.st {
            case .working: ProgressView()
            case .approval: Circle().fill(Color.accentColor).frame(width: 10, height: 10)
            case .queued: Text("Waiting").font(.subheadline).foregroundStyle(.secondary)
            default: Text(chat.tm).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 70)
        .contentShape(Rectangle())
    }
}

/// A round glass button beside a computer's name (Screen, Files).
struct GlassCircle: View {
    var symbol: String
    var label: LocalizedStringKey
    var size: CGFloat = 44
    var action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: size * 0.4, weight: .medium)).foregroundStyle(.primary)
                .frame(width: size, height: size)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .accessibilityLabel(Text(label))
    }
}

/// Rows grey under the finger, like a list's.
private struct RowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.background(Color(.systemFill).opacity(configuration.isPressed ? 1 : 0))
    }
}
