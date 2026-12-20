import SwiftUI

/// All computers and one entry for adding a computer.
struct ComputersView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        List {
            if !store.directory.computers.isEmpty {
                Section {
                    ForEach(store.directory.computers) { c in
                        NavigationLink(value: Route.computer(c.id)) {
                            HStack(spacing: 12) {
                                ComputerMark(c, size: 30, busy: store.directory.isBusy(c.id))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(c.name).lineLimit(1)
                                    Text(c.isCloud ? "Cloud · \(c.region ?? "")" : c.hw ?? "Your computer").font(.footnote).foregroundStyle(.secondary)
                                }
                                Spacer()
                                HStack(spacing: 5) {
                                    StatusDot(status: c.status)
                                    Text(c.status.label)
                                }
                                .font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            Section("Add") {
                NavigationLink(value: store.capabilities.createComputer ? Route.newComputer : .useOwnComputer) {
                    Label("New Computer", systemImage: "plus")
                }
            }
        }
        .navigationTitle("Computers")
    }
}

/// A new cloud computer, from Computers: the same Hall-of-Fame page as past the last computer in the pager.
/// Once it's made, its page opens in place of this one.
struct NewComputerView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        NewComputerPage(useOwn: {
            store.navigator.path.append(.useOwnComputer)
        })
        .background(PO.canvas)
        .navigationTitle("New Cloud Computer")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// Your own Mac or PC: install PuppyOne there and sign in with the same account.
struct UseOwnComputerView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        List {
            Section {
                step(1, "Open puppyone.ai on your Mac or PC", "Download PuppyOne and install it.")
                step(2, "Sign in as \(store.user.email)", "The same account as on this phone.")
                step(3, "Enable computer access", "Screen sharing and folder access are separate. Allow Agents on a folder to start chats there.")
            }
            Section {
                ShareLink(item: URL(string: "https://puppyone.ai/download")!) { Label("Send the Link to My Computer", systemImage: "square.and.arrow.up") }
            }
            Section {
                ForEach(store.directory.computers.filter { !$0.isCloud }) { computer in
                    Button {
                        store.navigator.path = []
                        store.navigator.openComputer(computer.id)
                    } label: {
                        Label(computer.name, systemImage: "laptopcomputer")
                    }
                }
                Button("Check again") { store.refreshPersonal() }
                    .accessibilityIdentifier("personal-refresh")
            }
        }
        .task { store.refreshPersonal() }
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
