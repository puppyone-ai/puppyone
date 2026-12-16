import SwiftUI

/// All computers, and the two ways to add one.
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
                if store.capabilities.createComputer {
                    NavigationLink(value: Route.newComputer) {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("New Cloud Computer")
                                Text("Keeps working when your phone is locked").font(.footnote).foregroundStyle(.secondary)
                            }
                        } icon: { Image(systemName: "cloud") }
                    }
                }
                NavigationLink(value: Route.useOwnComputer) {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Your Own Computer")
                            Text("Open PuppyOne on your Mac or PC").font(.footnote).foregroundStyle(.secondary)
                        }
                    } icon: { Image(systemName: "laptopcomputer") }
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
        NewComputerPage(made: { id in
            let nav = store.navigator
            nav.path.removeAll { $0 == .newComputer || $0 == .computers }
            if case .computer = nav.path.last {
                nav.path[nav.path.count - 1] = .computer(id)
            } else {
                nav.path.append(.computer(id))
            }
        }, useOwn: {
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
