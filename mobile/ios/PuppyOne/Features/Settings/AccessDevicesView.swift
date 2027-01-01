import SwiftUI

/// Only clients with computer access appear here.
struct AccessDevicesView: View {
    let access: DeviceAccess
    @State private var selected: AccessRow?

    var body: some View {
        List {
            Section {
                if let problem = access.problem {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Refresh") { access.refresh() }
                } else if access.busy {
                    ProgressView()
                } else if access.rows.isEmpty {
                    Text("No devices have requested computer access yet.").foregroundStyle(.secondary)
                } else {
                    ForEach(access.rows) { device in
                        HStack {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(device.name)
                                Text("\(device.platform) · \(device.suffix)")
                                    .font(.footnote.monospaced()).foregroundStyle(.secondary)
                            }
                            Spacer()
                            if device.isCurrent {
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
        .onAppear { access.show() }
        .onDisappear { access.hide() }
        .refreshable { await access.refresh()?.value }
        .confirmationDialog("Revoke computer access?", isPresented: Binding(
            get: { selected != nil }, set: { if !$0 { selected = nil } }
        ), titleVisibility: .visible, presenting: selected) { device in
            Button("Revoke Access", role: .destructive) { access.confirm(device) }
        } message: { device in
            Text("\(device.name) (\(device.suffix)) will lose access to your computers.")
        }
    }
}
