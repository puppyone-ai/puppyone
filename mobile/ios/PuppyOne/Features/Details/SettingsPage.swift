import SwiftUI

struct SettingsTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    var rename: () -> Void
    var look: () -> Void
    var restart: () -> Void
    var delete: () -> Void

    var body: some View {
        let canAct = store.capabilities.computerActions
        Section {
            if canAct {
                Button(action: rename) { LabeledContent("Name", value: c.name) }.tint(.primary)
                Button(action: look) {
                    LabeledContent("Look") { ComputerMark(c, size: 26) }
                }
                .tint(.primary)
            } else {
                LabeledContent("Name", value: c.name)
                LabeledContent("Look") { ComputerMark(c, size: 26) }
            }
        }
        Section {
            NavigationLink(value: Route.history(c.id)) {
                Label(c.isCloud ? "History" : "Changes", systemImage: "clock.arrow.circlepath")
            }
            .accessibilityIdentifier("computer-history")
        }
        if c.isCloud {
            if canAct {
                Section {
                    LabeledContent("Size", value: c.size ?? "")
                    LabeledContent("Region", value: c.region ?? "")
                    Picker("Sleep After", selection: Binding(get: { c.sleepAfter ?? "1 hour" }, set: { store.setSleepAfter(c.id, $0) })) {
                        ForEach(["15 minutes", "1 hour", "4 hours", "Never"], id: \.self) { Text($0) }
                    }
                } footer: { Text("It sleeps when no Agent has worked on it for this long. Sending a message wakes it.") }
                Section {
                    LabeledContent("Status") {
                        HStack(spacing: 6) {
                            StatusDot(status: c.status)
                            Text(c.status.label)
                        }
                    }
                    if c.status == .asleep { Button("Wake") { store.wakeComputer(c.id) } }
                    else { Button("Sleep Now") { store.sleepComputer(c.id) }.disabled(!c.status.isUp) }
                    Button("Restart…", action: restart).disabled(!c.status.isUp)
                }
                Section { Button("Delete Computer…", role: .destructive, action: delete) }
            } else {
                Section {
                    if let size = c.size, !size.isEmpty { LabeledContent("Size", value: size) }
                    if let region = c.region, !region.isEmpty { LabeledContent("Region", value: region) }
                    LabeledContent("Status") {
                        HStack(spacing: 6) {
                            StatusDot(status: c.status)
                            Text(c.status.label)
                        }
                    }
                } footer: {
                    Text("Rename, sleep or delete it in PuppyOne on your Mac or PC.")
                }
            }
        } else {
            Section {
                LabeledContent("System", value: c.hw ?? "")
                LabeledContent("Status", value: c.statusText)
            } footer: {
                Text(canAct
                    ? "Your own computer. Agents work on it while PuppyOne is open there."
                    : "Rename, sleep or delete it in PuppyOne on your Mac or PC.")
            }
            if canAct {
                Section { Button("Remove from PuppyOne…", role: .destructive, action: delete) }
            }
        }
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
