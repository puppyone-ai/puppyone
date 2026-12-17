import SwiftUI

/// A computer's history, from the top right of its Files. Your own computer's history is what changed in git.
struct ComputerHistoryView: View {
    @Environment(AppStore.self) private var store
    var cid: String

    var body: some View {
        if let c = store.directory.computer(cid) {
            Group {
                if store.capabilities.remoteFiles {
                    CoreHistoryTab(c: c)
                } else if c.isCloud {
                    HistoryTab(c: c)
                } else {
                    List { ChangesTab(c: c) }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
                }
            }
            .background(PO.canvas)
            .navigationTitle(c.isCloud ? "History" : "Changes")
            .navigationBarTitleDisplayMode(.inline)
        } else {
            ContentUnavailableView("Computer removed", systemImage: "desktopcomputer")
        }
    }
}
