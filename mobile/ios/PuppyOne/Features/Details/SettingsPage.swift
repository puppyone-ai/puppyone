import SwiftUI

/// A computer's settings, opened from the gear while exploring it: the computer and how it is, then flat rows
/// between hairlines, as desktop's settings are. Name, look and history; size, region and when it sleeps;
/// sleep or restart it now; delete it.
struct ComputerSettingsView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    @State private var renaming = false
    @State private var newName = ""
    @State private var lookPicker = false
    @State private var confirmRestart = false
    @State private var confirmDelete = false

    var body: some View {
        if let c = store.directory.computer(cid) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header(c)
                    SettingsRows(c: c, rename: startRename, look: { lookPicker = true },
                                 restart: { confirmRestart = true }, delete: { confirmDelete = true })
                }
                .padding(.bottom, 40)
            }
            .background(PO.canvas)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .alert("Rename Computer", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") { store.renameComputer(cid, to: newName) }
            }
            .sheet(isPresented: $lookPicker) { LookPicker(cid: cid).presentationDetents([.medium, .large]) }
            .confirmationDialog("Restart \(c.name)?", isPresented: $confirmRestart, titleVisibility: .visible) {
                Button("Restart") { store.restartComputer(cid) }
            } message: { Text("Agents working on it stop. Files stay.") }
            .confirmationDialog("Delete \(c.name)?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button(c.isCloud ? "Delete Computer" : "Remove", role: .destructive) { store.deleteComputer(cid) }
            } message: {
                Text(c.isCloud ? "Its files and chats are deleted for good." : "PuppyOne stops showing it here. Nothing on the computer is deleted.")
            }
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }

    private func header(_ c: Computer) -> some View {
        HStack(spacing: 14) {
            BigComputer(c, size: 56, face: .plain, badge: false)
            VStack(alignment: .leading, spacing: 1) {
                Text(c.name).font(PO.title).foregroundStyle(PO.ink).lineLimit(1)
                StatusLine(c: c)
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 10)
    }

    private func startRename() {
        newName = store.directory.computer(cid)?.name ?? ""
        renaming = true
    }
}

/// Up, asleep, starting or gone: a dot (or ring) and the word.
private struct StatusLine: View {
    var c: Computer
    var body: some View {
        HStack(spacing: 8) {
            switch c.status {
            case .running, .online: Circle().fill(PO.ok).frame(width: 7, height: 7)
            case .waking, .restarting, .creating: Ring(size: 12, color: PO.muted)
            case .asleep: Image(systemName: "moon.zzz.fill").imageScale(.small)
            case .offline, .unknown: Circle().fill(PO.subtle.opacity(0.6)).frame(width: 7, height: 7)
            }
            Text(c.statusText).lineLimit(1)
        }
        .font(PO.text)
        .foregroundStyle(PO.muted)
    }
}

/// The rows, in groups between hairlines.
private struct SettingsRows: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var rename: () -> Void
    var look: () -> Void
    var restart: () -> Void
    var delete: () -> Void

    var body: some View {
        let canAct = store.capabilities.computerActions
        Group {
            Rows {
                Row("Name", action: canAct ? rename : nil) { Text(c.name) }
                Row("Look", action: canAct ? look : nil) {
                    HStack(spacing: 6) {
                        ComputerMark(c, size: 22)
                        Text(store.shape(c.shape)?.nick ?? "")
                    }
                }
                NavigationLink(value: Route.history(c.id)) {
                    RowLine(label: c.isCloud ? "History" : "Changes", chevron: true) { EmptyView() }
                }
                .buttonStyle(PressRowStyle())
                .accessibilityIdentifier("computer-history")
            }
            if c.isCloud {
                cloud(canAct)
            } else {
                Rows {
                    Row("System") { Text(c.hw ?? "") }
                    Row("Status") { Text(c.statusText) }
                }
                Note(text: canAct ? "Your own computer. Agents work on it while PuppyOne is open there."
                                  : "Rename, sleep or delete it in PuppyOne on your Mac or PC.")
                if canAct {
                    Rows { ActionRow(title: "Remove from PuppyOne…", danger: true, action: delete) }
                }
            }
        }
    }

    @ViewBuilder private func cloud(_ canAct: Bool) -> some View {
        Rows {
            if let size = c.size, !size.isEmpty { Row("Size") { Text(size) } }
            if let region = c.region, !region.isEmpty { Row("Region") { Text(region) } }
            if canAct {
                Menu {
                    Picker("Sleep After", selection: Binding(get: { c.sleepAfter ?? "1 hour" }, set: { store.setSleepAfter(c.id, $0) })) {
                        ForEach(["15 minutes", "1 hour", "4 hours", "Never"], id: \.self) { Text($0) }
                    }
                } label: {
                    RowLine(label: "Sleep after", chevron: false) {
                        HStack(spacing: 8) {
                            Text(c.sleepAfter ?? "1 hour")
                            Image(systemName: "chevron.up.chevron.down").font(.system(size: 12, weight: .medium))
                        }
                    }
                }
                .buttonStyle(PressRowStyle())
            }
        }
        if canAct {
            Note(text: "It sleeps when no Agent has worked on it for this long. A message wakes it.")
            Rows {
                if c.status == .asleep {
                    ActionRow(title: "Wake") { store.wakeComputer(c.id) }
                } else {
                    ActionRow(title: "Sleep Now") { store.sleepComputer(c.id) }.disabled(!c.status.isUp)
                }
                ActionRow(title: "Restart…", action: restart).disabled(!c.status.isUp)
            }
            Rows { ActionRow(title: "Delete Computer…", danger: true, action: delete) }
        } else {
            Note(text: "Rename, sleep or delete it in PuppyOne on your Mac or PC.")
        }
    }
}

/// A group: a hairline above, each row with one below.
private struct Rows<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(PO.divider).frame(height: 1)
            content
        }
        .padding(.top, 22)
    }
}

/// A setting: its name on the left, its value on the right (tap to change it when `action` is set).
private struct Row<Value: View>: View {
    var label: LocalizedStringKey
    var action: (() -> Void)?
    @ViewBuilder var value: Value

    init(_ label: LocalizedStringKey, action: (() -> Void)? = nil, @ViewBuilder value: () -> Value) {
        self.label = label
        self.action = action
        self.value = value()
    }

    var body: some View {
        if let action {
            Button(action: action) { RowLine(label: label, chevron: false) { value } }.buttonStyle(PressRowStyle())
        } else {
            RowLine(label: label, chevron: false) { value }
        }
    }
}

private struct RowLine<Value: View>: View {
    var label: LocalizedStringKey
    var chevron: Bool
    var tint: Color = PO.ink
    var weight: Font.Weight = .regular
    @ViewBuilder var value: Value
    var body: some View {
        HStack(spacing: 10) {
            Text(label).foregroundStyle(tint).fontWeight(weight)
            Spacer(minLength: 12)
            value.foregroundStyle(PO.subtle).lineLimit(1)
            if chevron {
                Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(PO.subtle)
            }
        }
        .font(PO.text)
        .padding(.horizontal, 20)
        .frame(height: 50)
        .overlay(alignment: .bottom) { Rectangle().fill(PO.divider).frame(height: 1) }
        .contentShape(Rectangle())
    }
}

/// Something to do now, in ink (or red, for deleting).
private struct ActionRow: View {
    @Environment(\.isEnabled) private var enabled
    var title: LocalizedStringKey
    var danger = false
    var action: () -> Void
    var body: some View {
        Button(action: action) {
            RowLine(label: title, chevron: false, tint: danger ? PO.danger : PO.ink, weight: .medium) { EmptyView() }
                .opacity(enabled ? 1 : 0.4)
        }
        .buttonStyle(PressRowStyle())
    }
}

private struct Note: View {
    var text: LocalizedStringKey
    var body: some View {
        Text(text).font(PO.text).foregroundStyle(PO.subtle)
            .padding(.horizontal, 20).padding(.top, 8)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Shape and colour: twelve computers, twelve quiet colours.
struct LookPicker: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    var cid: String
    @State private var shape = ""
    @State private var color = ""

    var body: some View {
        NavigationStack {
            LookGrid(shape: $shape, color: $color)
                .navigationTitle("Look")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(role: .cancel) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button(role: .confirm) {
                            store.setLook(cid, shape: shape, color: color)
                            dismiss()
                        }
                    }
                }
        }
        .onAppear {
            if let c = store.directory.computer(cid) {
                shape = c.shape
                color = c.color
            }
        }
    }
}

struct LookGrid: View {
    @Environment(AppStore.self) private var store
    @Binding var shape: String
    @Binding var color: String

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                ComputerMark(shape: shape, color: color, size: 72).padding(.top, 8)
                Text(store.shape(shape)?.nick ?? "").font(.footnote).foregroundStyle(.secondary)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 12) {
                    ForEach(store.shapeOrder, id: \.self) { s in
                        Button { shape = s } label: {
                            ComputerMark(shape: s, color: color, size: 34)
                                .frame(width: 50, height: 50)
                                .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(s == shape ? Color.accentColor.opacity(0.15) : .clear))
                        }
                        .buttonStyle(.plain)
                    }
                }
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 14) {
                    ForEach(store.quietColors, id: \.self) { col in
                        Button { color = col } label: {
                            Circle().fill(Color(hex: col)).frame(width: 34, height: 34)
                                .overlay { if col == color { Circle().strokeBorder(.background, lineWidth: 3).padding(3) } }
                                .overlay { if col == color { Circle().strokeBorder(Color(hex: col), lineWidth: 2).padding(-3) } }
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(20)
        }
    }
}
