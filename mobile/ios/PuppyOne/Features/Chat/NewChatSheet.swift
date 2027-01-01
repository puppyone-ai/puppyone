import SwiftUI

/// A new chat from Home: pick where it works (a computer's folder); the composer under the list picks the
/// Agent and says what to do.
struct NewChatSheet: View {
    var demoOpenAgentMenu = false
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var place: Place?

    var body: some View {
        NavigationStack {
            List {
                ForEach(store.directory.computers.filter { $0.status != .creating && $0.canStartChat }) { c in
                    Section {
                        if c.folders.isEmpty {
                            Button { selectPlace(Place(cid: c.id, folder: nil)) } label: {
                                HStack(spacing: 12) {
                                    Image(systemName: "folder.fill").font(.system(size: 19))
                                        .foregroundStyle(c.status == .offline ? AnyShapeStyle(.tertiary) : AnyShapeStyle(Color.accentColor))
                                        .frame(width: 26)
                                    Text("Home folder").foregroundStyle(c.status == .offline ? .secondary : .primary).lineLimit(1)
                                    Spacer()
                                    if place == Place(cid: c.id, folder: nil) {
                                        Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                                    }
                                }
                            }
                        } else {
                            ForEach(c.folders, id: \.self) { f in
                                Button { selectPlace(Place(cid: c.id, folder: f)) } label: {
                                    HStack(spacing: 12) {
                                        Image(systemName: "folder.fill").font(.system(size: 19))
                                            .foregroundStyle(c.status == .offline ? AnyShapeStyle(.tertiary) : AnyShapeStyle(Color.accentColor))
                                            .frame(width: 26)
                                        Text(c.label(for: f)).foregroundStyle(c.status == .offline ? .secondary : .primary).lineLimit(1)
                                        Spacer()
                                        if place == Place(cid: c.id, folder: f) {
                                            Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                                        }
                                    }
                                }
                            }
                        }
                    } header: {
                        HStack(spacing: 10) {
                            ComputerMark(c, size: 22, busy: store.directory.isBusy(c.id))
                            Text(c.name).font(.subheadline.weight(.semibold)).foregroundStyle(.primary)
                            Spacer()
                            if let note = note(c) { Text(note).font(.footnote).foregroundStyle(.secondary) }
                        }
                        .textCase(nil)
                    }
                }
                Color.clear.frame(height: 120).listRowBackground(Color.clear)
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Where it works")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .cancel) { dismiss() } }
            }
            .safeAreaInset(edge: .bottom) { bottomBar }
        }
        .onAppear {
            if let p = store.navigator.newChatPlace {
                if let c = store.directory.computer(p.cid) {
                    place = Place(cid: p.cid, folder: p.folder ?? c.validFolder(nil))
                }
            } else if let c = store.directory.computers.first(where: { $0.status.isUp && $0.isCloud }) ?? store.directory.computers.first {
                place = Place(cid: c.id, folder: c.validFolder(nil))
            }
        }
        .onChange(of: store.directory.computers) { _, next in
            if place == nil, let c = next.first(where: { $0.status.isUp && $0.isCloud }) ?? next.first {
                selectPlace(Place(cid: c.id, folder: c.validFolder(nil)))
            }
        }
        .onDisappear { store.navigator.clearNewChatDraft() }
    }

    private func selectPlace(_ next: Place) { place = next }

    private var bottomBar: some View {
        ChatStarter(place: place, initialText: store.navigator.newChatText, demoOpenAgentMenu: demoOpenAgentMenu) { id in
            dismiss()
            store.navigator.path.append(.chat(id))
        }
    }

    private func note(_ c: Computer) -> String? {
        if c.computeIssue != nil { return c.statusText }
        return switch c.status {
        case .asleep: "Asleep · wakes when you send"
        case .offline: "Offline · runs when it’s back"
        case .waking, .restarting, .pausing, .retained, .notCreated: c.status.label
        default: nil
        }
    }
}
