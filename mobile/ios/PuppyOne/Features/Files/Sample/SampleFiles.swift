import SwiftUI
import WebKit

/// A file: web pages render, Markdown reads, code shows its lines.
struct FileView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]

    var body: some View {
        let node = store.fileNode(cid, path: path)
        let body = store.fileBody(cid, path: path)
        Group {
            switch body?.kind {
            case "html": WebPage(html: FitnessPage.html).ignoresSafeArea(edges: .bottom)
            case "md":
                ScrollView {
                    VStack(alignment: .leading, spacing: 22) {
                        HStack(spacing: 8) {
                            FileTile(kind: "markdown", size: 20)
                            Text("Edited \(node?.d ?? "")").foregroundStyle(PO.subtle)
                        }
                        .font(PO.text)
                        BlocksView(blocks: body?.blocks ?? [])
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 24)
                }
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
                NoPreview(name: node?.n ?? "", kind: node.map { FileItem(sample: $0).kind } ?? "file",
                          detail: "\(node?.sz ?? "") · Edited \(node?.d ?? "")")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PO.canvas)
        .safeAreaInset(edge: .bottom) { AskAboutBar(name: path.last ?? "") { askAbout(node) } }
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
