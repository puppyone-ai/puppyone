import SwiftUI
import WebKit

struct FilesTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    @State private var opened: Set<String> = []
    @State private var closed: Set<String> = []

    var body: some View {
        if c.status == .offline {
            Section { ContentUnavailableView("\(c.name) is offline", systemImage: "wifi.slash", description: Text("Files show again when it’s back. Last seen \(c.seen ?? "a while ago").")) }
        } else if c.status == .creating {
            Section { ProgressView(value: store.backend.provisioning?.createProgress(computerId: c.id) ?? 0) { Text("Setting up \(c.name)…") } }
        } else {
            Section {
                let roots = store.backend.localContent?.rootFolders(computerId: c.id) ?? []
                ForEach(roots) { top in
                    let isOpen = opened.contains(top.n) || (top.n == roots.first?.n && !closed.contains(top.n))
                    Button {
                        withAnimation {
                            if isOpen {
                                opened.remove(top.n)
                                closed.insert(top.n)
                            } else {
                                opened.insert(top.n)
                                closed.remove(top.n)
                            }
                        }
                    } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "folder.fill").font(.system(size: 20)).foregroundStyle(Color.accentColor).frame(width: 26)
                            Text(top.n).foregroundStyle(.primary)
                            Spacer()
                            Text(top.itemCount).foregroundStyle(.secondary)
                            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                                .rotationEffect(.degrees(isOpen ? 90 : 0))
                        }
                    }
                    if isOpen {
                        ForEach(top.kids ?? []) { n in
                            NavigationLink(value: n.isFolder ? Route.folder(c.id, [top.n, n.n]) : Route.file(c.id, [top.n, n.n])) {
                                FileRow(node: n)
                            }
                            .padding(.leading, 36)
                        }
                    }
                }
            }
        }
    }
}

struct FileRow: View {
    var node: FileNode
    var body: some View {
        HStack(spacing: 12) {
            FileIcon(node: node)
            Text(node.n).lineLimit(1)
            Spacer(minLength: 8)
            Text(node.isFolder ? node.itemCount : node.sz ?? "").foregroundStyle(.secondary)
        }
    }
}

/// A folder anywhere below a computer's top folders.
struct FolderView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    var body: some View {
        let n = store.backend.localContent?.fileNode(computerId: cid, path: path)
        List {
            if let kids = n?.kids, !kids.isEmpty {
                ForEach(kids) { k in
                    NavigationLink(value: k.isFolder ? Route.folder(cid, path + [k.n]) : Route.file(cid, path + [k.n])) { FileRow(node: k) }
                }
            } else {
                ContentUnavailableView("Empty folder", systemImage: "folder")
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationSubtitle(store.directory.computer(cid)?.name ?? "")
        .toolbar {
            if store.capabilities.terminal {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { store.navigator.path.append(.terminal(cid, path.joined(separator: "/"))) } label: { Image(systemName: "apple.terminal") }
                }
            }
            ToolbarItem(placement: .bottomBar) {
                Button { store.navigator.startNewChat(cid, folder: path.joined(separator: "/")) } label: {
                    Label("New Chat Here", systemImage: "square.and.pencil").labelStyle(.titleAndIcon)
                }
            }
        }
    }
}

/// A file: web pages render, Markdown reads, code shows its lines.
struct FileView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    var body: some View {
        let node = store.backend.localContent?.fileNode(computerId: cid, path: path)
        let body = store.backend.localContent?.fileBody(computerId: cid, path: path)
        Group {
            switch body?.kind {
            case "html": WebPage(html: FitnessPage.html).ignoresSafeArea(edges: .bottom)
            case "md":
                ScrollView { BlocksView(blocks: body?.blocks ?? []).frame(maxWidth: .infinity, alignment: .leading).padding(20) }
            case "code":
                ScrollView([.vertical, .horizontal]) {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(Array((body?.lines ?? []).enumerated()), id: \.offset) { i, l in
                            HStack(alignment: .firstTextBaseline, spacing: 14) {
                                Text("\(i + 1)").foregroundStyle(.tertiary).frame(width: 22, alignment: .trailing)
                                Text(l.isEmpty ? " " : l).textSelection(.enabled)
                            }
                        }
                    }
                    .font(.system(.footnote, design: .monospaced))
                    .padding(16)
                }
            default:
                ContentUnavailableView {
                    Label(node?.n ?? "File", systemImage: node.map(fileSymbol) ?? "doc")
                } description: {
                    Text("\(node?.sz ?? "") · Edited \(node?.d ?? "")\nNo preview on the phone. Ask an Agent about it.")
                } actions: {
                    Button("Ask About This File") { askAbout(node) }.buttonStyle(.glassProminent)
                }
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { askAbout(node) } label: { Label("Ask About This File", systemImage: "bubble.left") }
                    ShareLink(item: (body?.lines ?? body?.blocks?.map(\.text) ?? [path.joined(separator: "/")]).joined(separator: "\n")) {
                        Label("Share", systemImage: "square.and.arrow.up")
                    }
                    Button { store.navigator.path.append(.folder(cid, Array(path.dropLast()))) } label: { Label("Show in Folder", systemImage: "folder") }
                        .disabled(path.count < 2)
                } label: { Image(systemName: "ellipsis") }
            }
        }
    }

    private func askAbout(_ node: FileNode?) {
        store.navigator.startNewChat(cid, folder: path.dropLast().joined(separator: "/"), text: "看一下 \(node?.n ?? "")：")
    }
}

struct WebPage: UIViewRepresentable {
    var html: String
    func makeUIView(context: Context) -> WKWebView {
        let v = WKWebView()
        v.isOpaque = false
        v.backgroundColor = .clear
        v.loadHTMLString(html, baseURL: nil)
        return v
    }
    func updateUIView(_ v: WKWebView, context: Context) {}
}

/// The page the sample's Agent built: weekly training volume.
enum FitnessPage {
    static let weeks: [Int] = [40, 55, 48, 62, 58, 70, 66, 82]
    static var html: String {
        let bars = weeks.enumerated().map { i, v in
            "<div class=b><i style='height:\(v)%'></i><span>W\(i + 1)</span></div>"
        }.joined()
        return """
        <!doctype html><meta name=viewport content='width=device-width,initial-scale=1'>
        <style>
        :root{color-scheme:light dark}
        body{font:17px -apple-system,system-ui;margin:0;padding:22px 20px;background:Canvas;color:CanvasText}
        h1{font-size:28px;margin:0 0 4px} p{margin:0;color:#8A8782}
        .card{margin-top:22px;padding:18px;border-radius:18px;background:color-mix(in srgb,CanvasText 5%,Canvas)}
        .chart{display:flex;align-items:flex-end;gap:10px;height:200px;margin-top:14px}
        .b{flex:1;height:100%;display:flex;flex-direction:column;justify-content:flex-end;align-items:center;gap:6px}
        .b i{display:block;width:100%;border-radius:6px 6px 2px 2px;background:#2a78d6}
        .b:last-child i{background:#1baf7a} .b span{font-size:12px;color:#8A8782}
        .stats{display:flex;gap:12px;margin-top:14px} .stats div{flex:1;padding:14px;border-radius:14px;background:color-mix(in srgb,CanvasText 5%,Canvas)}
        .stats b{display:block;font-size:24px}
        </style>
        <h1>我的健身</h1><p>最近 8 周训练量（kg）</p>
        <div class=card><b>每周训练量</b><div class=chart>\(bars)</div></div>
        <div class=stats><div><b>82 kg</b>本周</div><div><b>+105%</b>8 周涨幅</div><div><b>214</b>条记录</div></div>
        """
    }
}
