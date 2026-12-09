import SwiftUI

/// Account, plan, notifications, appearance, computers, sign out.
struct SettingsView: View {
    @Environment(AppStore.self) private var store
    @State private var confirmSignOut = false

    var body: some View {
        @Bindable var store = store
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
                        HStack { Text(plan.name); Spacer(); Text("Resets \(plan.resets)").font(.subheadline).foregroundStyle(.secondary) }
                        ProgressView(value: plan.used)
                        Text("\(Int(plan.used * 100))% of this month’s credits used").font(.footnote).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 4)
                }
            }
            if !store.spaces.isEmpty {
                Section("Spaces") {
                    ForEach(store.spaces, id: \.id) { sp in
                        LabeledContent(sp.name, value: "\(store.computers.filter { $0.space == sp.name }.count)")
                    }
                }
            }
            Section("Tell me when") {
                Toggle("An Agent finishes", isOn: $store.notifyFinish)
                Toggle("An Agent needs me", isOn: $store.notifyNeedsMe)
                Toggle("A computer sleeps or wakes", isOn: $store.notifySleepWake)
            }
            Section {
                Picker("Appearance", selection: $store.appearance) { ForEach(Appearance.allCases, id: \.self) { Text($0.rawValue) } }
                NavigationLink(value: Route.computers) { LabeledContent("Computers", value: "\(store.computers.count)") }
            }
            Section {
                Button("Sign Out", role: .destructive) { confirmSignOut = true }
            }
        }
        .navigationTitle("Settings")
        .confirmationDialog("Sign out?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign Out", role: .destructive) { store.backend.account.signOut() }
        } message: { Text("Agents on your computers keep working.") }
    }
}
