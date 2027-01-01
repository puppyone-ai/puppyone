import SwiftUI

/// The live picture; once you've taken over, drag moves the pointer and a tap clicks.
struct LiveScreenView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    /// The island's thumbnail: the picture only, no words.
    var compact = false
    @State private var attachment: ScreenFeed?

    var body: some View {
        let feed = store.screenFeed(cid)
        let target = store.directory.computer(cid)?.target
        let ratio: CGFloat = {
            guard let size = feed?.size, size.width > 0, size.height > 0 else { return 4.0 / 3.0 }
            return size.width / size.height
        }()
        ZStack {
            Color.black
            if let feed {
                if let image = feed.image ?? feed.poster {
                    Image(decorative: image, scale: 1).resizable().interpolation(.medium)
                        .opacity(isLive(feed.state) ? 1 : 0.35)
                }
                if !compact && !isLive(feed.state) { StateLine(feed: feed) }
            }
        }
        .aspectRatio(ratio, contentMode: .fit)
        .onAppear {
            // A glance consumes a cached frame; it never owns a compute lease.
            if !compact, attachment == nil, let target { attachment = store.attachScreen(target) }
        }
        .onDisappear {
            attachment?.detach()
            attachment = nil
        }
    }

    private func isLive(_ s: ScreenState) -> Bool { if case .live = s { true } else { false } }
}

/// Why there's no live picture yet, and the way on.
private struct StateLine: View {
    var feed: ScreenFeed
    var body: some View {
        VStack(spacing: 10) {
            switch feed.state {
            case .opening(let stage):
                ProgressView().tint(.white)
                Text(stage.isEmpty ? String(localized: "Connecting…") : stage)
            case .asleep:
                Image(systemName: "moon.zzz").font(.title2)
                Text("Asleep")
                Button("Wake") { feed.retry(wake: true) }.buttonStyle(.glass)
            case .planRequired:
                Image(systemName: "lock").font(.title2)
                Text("Your plan doesn’t include a screen.")
            case .noDesktop(let pending):
                Image(systemName: "display").font(.title2)
                Text(pending ? "Adding a desktop to this computer…" : "This computer has no desktop.")
            case .off:
                Image(systemName: "eye.slash").font(.title2)
                Text("Its screen is turned off.")
            case .unavailable:
                Image(systemName: "display").font(.title2)
                Text("No screen here.")
            case .failed(let message):
                Image(systemName: "exclamationmark.triangle").font(.title2)
                Text(message)
                Button("Try Again") { feed.retry(wake: false) }.buttonStyle(.glass)
            case .live:
                EmptyView()
            }
        }
        .font(.footnote)
        .multilineTextAlignment(.center)
        .foregroundStyle(.white.opacity(0.85))
        .padding(16)
        .environment(\.colorScheme, .dark)
    }
}
