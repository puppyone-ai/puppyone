import SwiftUI

/// A shell on the computer, in the chat's folder.
struct TerminalView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var folder: String?
    @State private var line = ""
    @FocusState private var typing: Bool

    var body: some View {
        let log = store.backend.localContent?.terminalLog(computerId: cid) ?? []
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Connected to \(store.directory.computer(cid)?.name ?? ""). Type help.").foregroundStyle(.gray)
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
                    .onSubmit {
                        store.backend.localContent?.runTerminal(computerId: cid, folder: folder, line: line)
                        line = ""
                        typing = true
                    }
            }
            .font(.system(.body, design: .monospaced))
            .padding(.horizontal, 16).padding(.vertical, 12)
            .background(Color(hex: "#1B1C1F"))
        }
        .navigationTitle("Terminal")
        .navigationSubtitle("\(store.directory.computer(cid)?.name ?? "") · \(folder ?? "~")")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarColorScheme(.dark, for: .navigationBar)
        .environment(\.colorScheme, .dark)
        .onAppear { typing = true }
    }
}
