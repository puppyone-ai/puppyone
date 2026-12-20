import SwiftUI

private extension AccessDevice {
    var accessID: String { registration() }
}

/// Only clients with computer access appear here, not the computers they visit.
struct AccessDevicesView: View {
    @Environment(AppStore.self) private var store
    @State private var devices: [AccessDevice] = []
    @State private var selected: AccessDevice?
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        List {
            Section {
                if let problem {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Refresh") { Task { await load() } }
                } else if busy {
                    ProgressView()
                } else if devices.isEmpty {
                    Text("No devices have requested computer access yet.").foregroundStyle(.secondary)
                } else {
                    ForEach(devices, id: \.accessID) { device in
                        HStack {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(device.displayName())
                                Text("\(device.platform()) · \(device.registration().suffix(6))")
                                    .font(.footnote.monospaced()).foregroundStyle(.secondary)
                            }
                            Spacer()
                            if device.isCurrent() {
                                Text("This device").font(.footnote).foregroundStyle(.secondary)
                            } else {
                                Button("Revoke", role: .destructive) { selected = device }
                                    .buttonStyle(.borderless)
                            }
                        }
                    }
                }
            } footer: {
                Text("These devices can access your computers. Removing access doesn’t delete a computer or its files. To leave this device, sign out in Settings.")
            }
        }
        .navigationTitle("Device Access")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
        .confirmationDialog("Revoke computer access?", isPresented: Binding(
            get: { selected != nil }, set: { if !$0 { selected = nil } }
        ), titleVisibility: .visible, presenting: selected) { device in
            Button("Revoke Access", role: .destructive) { Task { await load(removing: device) } }
        } message: { device in
            Text("\(device.displayName()) (\(device.registration().suffix(6))) will lose access to your computers.")
        }
    }

    private func load(removing device: AccessDevice? = nil) async {
        guard !busy else { return }
        busy = true
        problem = nil
        defer { busy = false }
        do {
            if let device { try await device.revoke() }
            let next = try await store.accessDevices()
            guard !Task.isCancelled else { return }
            devices = next
        } catch {
            devices = []
            problem = (error as? MobileError)?.text ?? error.localizedDescription
        }
    }
}
