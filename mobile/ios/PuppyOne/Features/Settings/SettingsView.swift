import SwiftUI

/// Account, plan, notifications, appearance, computers, sign out.
struct SettingsView: View {
    @Environment(AppStore.self) private var store
    @State private var confirmSignOut = false

    var body: some View {
        @Bindable var preferences = store.preferences
        List {
            Section {
                HStack(spacing: 14) {
                    Avatar(name: store.user.name, size: 56)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(store.user.name).font(.title3.weight(.semibold))
                        Text(store.user.email).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 6)
            }
            if let plan = store.plan {
                Section("Plan") {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text(plan.name)
                            Spacer()
                            Text("Resets \(plan.resets)").font(.subheadline).foregroundStyle(.secondary)
                        }
                        ProgressView(value: plan.used)
                        Text("\(Int(plan.used * 100))% of this month’s credits used").font(.footnote).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 4)
                }
            }
            if !store.directory.spaces.isEmpty {
                Section("Organizations") {
                    ForEach(store.directory.spaces, id: \.id) { sp in
                        LabeledContent(sp.name, value: "\(store.directory.computers.filter { $0.isCloud && $0.organizationId == sp.id }.count)")
                    }
                }
            }
            Section("Tell me when") {
                Toggle("An Agent finishes", isOn: $preferences.notifyFinish)
                Toggle("An Agent needs me", isOn: $preferences.notifyNeedsMe)
                Toggle("A computer sleeps or wakes", isOn: $preferences.notifySleepWake)
            }
            Section {
                Picker("Appearance", selection: $preferences.appearance) { ForEach(Appearance.allCases, id: \.self) { Text($0.rawValue) } }
                NavigationLink(value: Route.computers) { LabeledContent("Computers", value: "\(store.directory.computers.count)") }
                if let access = store.deviceAccess {
                    NavigationLink("Device Access") { AccessDevicesView(access: access) }
                        .accessibilityIdentifier("device-access")
                }
            }
            Section {
                Button("Sign Out", role: .destructive) { confirmSignOut = true }
            }
        }
        .navigationTitle("Settings")
        .confirmationDialog("Sign out?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign Out", role: .destructive) { store.signOut() }
        } message: { Text("Agents on your computers keep working.") }
    }
}
