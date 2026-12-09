import SwiftUI

/// All computers, and the two ways to add one.
struct ComputersView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        List {
            if !store.computers.isEmpty {
                Section {
                    ForEach(store.computers) { c in
                        NavigationLink(value: Route.computer(c.id)) {
                            HStack(spacing: 12) {
                                ComputerMark(c, size: 30, busy: store.isBusy(c.id))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(c.name).lineLimit(1)
                                    Text(c.isCloud ? "Cloud · \(c.region ?? "")" : c.hw ?? "Your computer").font(.footnote).foregroundStyle(.secondary)
                                }
                                Spacer()
                                HStack(spacing: 5) { StatusDot(status: c.status); Text(c.status.label) }.font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            Section("Add") {
                if store.capabilities.createComputer {
                    NavigationLink(value: Route.newComputer) {
                        Label { VStack(alignment: .leading, spacing: 2) { Text("New Cloud Computer"); Text("Keeps working when your phone is locked").font(.footnote).foregroundStyle(.secondary) } }
                            icon: { Image(systemName: "cloud") }
                    }
                }
                NavigationLink(value: Route.useOwnComputer) {
                    Label { VStack(alignment: .leading, spacing: 2) { Text("Your Own Computer"); Text("Open PuppyOne on your Mac or PC").font(.footnote).foregroundStyle(.secondary) } }
                        icon: { Image(systemName: "laptopcomputer") }
                }
            }
        }
        .navigationTitle("Computers")
    }
}

/// A new cloud computer: how it looks, what it's called, how big, where.
struct NewComputerView: View {
    @Environment(AppStore.self) private var store
    @State private var shape = ""
    @State private var color = ""
    @State private var name = ""
    @State private var size = "Small · 2 vCPU · 4 GB"
    @State private var region = "Singapore"
    static let sizes = ["Small · 2 vCPU · 4 GB", "Medium · 4 vCPU · 8 GB", "Large · 8 vCPU · 16 GB"]
    static let regions = ["Singapore", "Tokyo", "Frankfurt", "US West", "US East"]

    var body: some View {
        Form {
            Section {
                LookGrid(shape: $shape, color: $color)
                    .frame(height: 330)
                    .listRowInsets(EdgeInsets())
            }
            Section {
                TextField("Name", text: $name)
            } header: { Text("Name") }
            Section {
                Picker("Size", selection: $size) { ForEach(Self.sizes, id: \.self) { Text($0.components(separatedBy: " · ").first ?? $0).tag($0) } }
                Picker("Region", selection: $region) { ForEach(Self.regions, id: \.self) { Text($0) } }
            } footer: {
                Text("\(size.components(separatedBy: " · ").dropFirst().joined(separator: " · ")). Uses your plan’s credits while it’s awake; asleep it costs nothing.")
            }
        }
        .navigationTitle("New Cloud Computer")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                if store.capabilities.createComputer {
                    Button("Create") {
                        if let id = store.backend.createComputer(name: name.isEmpty ? defaultName : name, shape: shape, color: color, size: size, region: region) {
                            store.path.removeAll { $0 == .newComputer || $0 == .computers }
                            store.path.append(.computer(id))
                        }
                    }
                    .buttonStyle(.glassProminent)
                }
            }
        }
        .onAppear {
            guard shape.isEmpty else { return }
            let used = Set(store.computers.map(\.shape))
            shape = store.shapeOrder.first { !used.contains($0) } ?? store.shapeOrder.randomElement() ?? "macbook"
            let usedC = Set(store.computers.map(\.color))
            color = store.quietColors.first { !usedC.contains($0) } ?? store.quietColors.first ?? "#5F6670"
        }
    }

    private var defaultName: String { store.shape(shape)?.nick ?? "Cloud computer" }
}

/// Your own Mac or PC: install PuppyOne there and sign in with the same account.
struct UseOwnComputerView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        List {
            Section {
                step(1, "Open puppyone.ai on your Mac or PC", "Download PuppyOne and install it.")
                step(2, "Sign in as \(store.user.email)", "The same account as on this phone.")
                step(3, "It shows up here", "Agents work in its folders while PuppyOne is open on it.")
            }
            Section {
                ShareLink(item: URL(string: "https://puppyone.ai/download")!) { Label("Send the Link to My Computer", systemImage: "square.and.arrow.up") }
            }
            Section {
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Waiting for your computer…").foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle("Your Own Computer")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func step(_ n: Int, _ title: String, _ sub: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Text("\(n)").font(.subheadline.weight(.semibold)).foregroundStyle(.white)
                .frame(width: 26, height: 26).background(Circle().fill(Color.accentColor))
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(sub).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}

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
            Button("Sign Out", role: .destructive) { store.backend.signOut() }
        } message: { Text("Agents on your computers keep working.") }
    }
}

/// A shell on the computer, in the chat's folder.
struct TerminalView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var folder: String?
    @State private var line = ""
    @FocusState private var typing: Bool

    var body: some View {
        let log = store.backend.terminalLog(computerId: cid)
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Connected to \(store.computer(cid)?.name ?? ""). Type help.").foregroundStyle(.gray)
                    ForEach(Array(log.enumerated()), id: \.offset) { i, l in
                        Text(l).foregroundStyle(l.contains(" $ ") ? .green : .white).textSelection(.enabled).id(i)
                    }
                }
                .font(.system(.footnote, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
            }
            .onChange(of: log.count) { _, n in withAnimation { proxy.scrollTo(n - 1, anchor: .bottom) } }
        }
        .background(Color(hex: "#111214"))
        .safeAreaInset(edge: .bottom) {
            HStack(spacing: 8) {
                Text("$").foregroundStyle(.green)
                TextField("", text: $line, prompt: Text("command").foregroundStyle(.gray))
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .foregroundStyle(.white)
                    .focused($typing)
                    .onSubmit { store.backend.runTerminal(computerId: cid, folder: folder, line: line); line = ""; typing = true }
            }
            .font(.system(.body, design: .monospaced))
            .padding(.horizontal, 16).padding(.vertical, 12)
            .background(Color(hex: "#1B1C1F"))
        }
        .navigationTitle("Terminal")
        .navigationSubtitle("\(store.computer(cid)?.name ?? "") · \(folder ?? "~")")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarColorScheme(.dark, for: .navigationBar)
        .environment(\.colorScheme, .dark)
        .onAppear { typing = true }
    }
}
