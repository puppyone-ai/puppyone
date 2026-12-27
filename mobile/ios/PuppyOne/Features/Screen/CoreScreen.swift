import os
import SwiftUI

// A computer's live screen through the shared core: WebRTC and RFB, drawn natively.

/// One computer's live screen, shared by every view showing it (screen tab, island, full screen).
/// The stream opens with the first view and ends a moment after the last one goes.
@MainActor @Observable
final class ScreenFeed {
    let cid: String
    var state: ScreenState = .opening(stage: "")
    var image: CGImage?
    /// The last picture seen once the stream ends: what the computer shows on Home.
    var poster: CGImage?
    /// The remote display, in its pixels.
    var size: CGSize = .zero
    var displays: [DisplayChoice] = []
    var canControl = false
    private(set) var pointer = ScreenPointer()
    var keyboardDraft = ""

    func selectDisplay(_ id: String) {
        guard displays.contains(where: { $0.id == id && !$0.selected }) else { return }
        releaseInput()
        guard live?.selectDisplay(id: id) == true else { return }
        state = .opening(stage: "")
        pointer = ScreenPointer()
        size = .zero
        canControl = false
        image = nil
        poster = nil
    }

    func control(_ enabled: Bool) -> Bool { live?.enableInput(enabled: enabled) == true }
    @ObservationIgnored private var live: LiveScreen?
    @ObservationIgnored private var listener: ScreenListener?
    @ObservationIgnored private var users = 0
    @ObservationIgnored private var generation = 0
    private(set) var inputEnabled = false

    func enableInput(remote: Bool) {
        guard !inputEnabled, !remote || control(true) else { return }
        inputEnabled = true
    }

    func releaseInput() {
        guard inputEnabled else { return }
        perform(.release)
        keyboardDraft = ""
        inputEnabled = false
        _ = control(false)
    }


    init(cid: String) { self.cid = cid }

    func attach(_ screenService: any ScreenService) {
        users += 1
        guard live == nil else { return }
        generation += 1
        let token = generation
        let l = ScreenListener(
            onState: { [weak self] next in
                guard let self, token == self.generation else { return }
                self.state = self.live?.state() ?? next
                self.displays = self.live?.displayChoices() ?? []
                self.canControl = self.live?.canControl() == true
                if !ScreenStatus(self.state).live || !self.canControl { self.releaseInput() }
                switch self.state {
                case .opening, .live: break
                default:
                    self.image = nil
                    self.poster = nil
                    self.size = .zero
                }
            },
            onFrame: { [weak self] image, size in
                guard let self, token == self.generation else { return }
                self.image = image
                if self.size != size { self.size = size }
            }
        )
        listener = l
        live = try? screenService.openScreen(computerId: cid, rgba: false, events: l)
        l.bind(live)
        if let live {
            state = live.state()
            canControl = live.canControl()
            displays = live.displayChoices()
        } else { state = .failed(message: String(localized: "The screen couldn’t open.")) }
        l.pull()
    }

    func refresh() {
        switch state {
        case .failed, .off, .unavailable, .noDesktop: retry(wake: false)
        default: break
        }
    }

    func detach() {
        users = max(0, users - 1)
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(2))
            if users <= 0 { close() }
        }
    }

    func close() {
        generation += 1
        releaseInput()
        state = .opening(stage: "")
        canControl = false
        displays = []
        if let image { poster = image }
        live?.leave()
        live = nil
        listener?.bind(nil)
        listener = nil
        image = nil
        users = 0
    }

    func retry(wake: Bool) { live?.retry(wake: wake) }

    var pointerDisplay: CGSize {
        if size.width > 0, size.height > 0 { return size }
        if case let .live(width, height) = state, width > 0, height > 0 {
            return CGSize(width: Int(width), height: Int(height))
        }
        // The local preview has no video frames.
        return CGSize(width: 1920, height: 1200)
    }

    func perform(_ action: ScreenPointer.Action) {
        guard inputEnabled else { return }
        pointer.apply(action, display: pointerDisplay) { [live] x, y, mask in
            live?.pointer(x: x, y: y, buttons: mask)
        }
    }

    func submitText() {
        guard inputEnabled, !keyboardDraft.isEmpty else { return }
        live?.typeText(text: keyboardDraft)
        keyboardDraft = ""
    }

    func press(_ key: String) {
        guard inputEnabled else { return }
        live?.press(name: key)
    }
}

/// The core's calls arrive on its threads; pictures are made there and handed to the main actor.
final class ScreenListener: ScreenEvents, VideoOutput, Sendable {
    private let decoder = OSAllocatedUnfairLock(uncheckedState: VideoDecoder())
    private let pending = OSAllocatedUnfairLock<(UInt64, CGImage)?>(uncheckedState: nil)

    func decode(data: Data, generation: UInt64) -> VideoSize? {
        guard let image = decoder.withLockUnchecked({ $0.image(data, generation: generation) }) else { return nil }
        present(image, generation: generation)
        return VideoSize(width: UInt32(image.width), height: UInt32(image.height))
    }

    /// H.264 and raw frames share the same latest-picture slot. A slow main
    /// actor never queues an entire desktop's worth of images.
    private func present(_ image: CGImage, generation: UInt64) {
        let schedule = pending.withLockUnchecked { current in
            let idle = current == nil
            if let current, current.0 > generation { return false }
            current = (generation, image)
            return idle
        }
        if schedule {
            Task { @MainActor [weak self] in
                guard let self else { return }
                let latest = self.pending.withLockUnchecked { current in
                    defer { current = nil }
                    return current
                }
                guard let (run, frame) = latest, let live = self.liveBox.withLock({ $0 }),
                      live.acceptsFrame(generation: run) else { return }
                self.onFrame(frame, CGSize(width: frame.width, height: frame.height))
            }
        }
    }

    private let liveBox = OSAllocatedUnfairLock<LiveScreen?>(initialState: nil)
    private let onState: @MainActor @Sendable (ScreenState) -> Void
    private let onFrame: @MainActor @Sendable (CGImage, CGSize) -> Void
    private let queue = DispatchQueue(label: "ai.puppyone.screen")

    init(
        onState: @escaping @MainActor @Sendable (ScreenState) -> Void,
        onFrame: @escaping @MainActor @Sendable (CGImage, CGSize) -> Void
    ) {
        self.onState = onState
        self.onFrame = onFrame
    }

    func bind(_ live: LiveScreen?) {
        liveBox.withLock { $0 = live }
    }

    func changed() {
        guard let live = liveBox.withLock({ $0 }) else { return }
        let nextState = live.state()
        let onState = self.onState
        Task { @MainActor in onState(nextState) }
    }

    func frame() { pull() }

    func pull() {
        queue.async { [weak self] in
            guard let self,
                  let live = self.liveBox.withLock({ $0 }),
                  let frame = live.takeFrame(),
                  let image = Self.image(frame) else {
                return
            }
            self.present(image, generation: frame.generation)
        }
    }

    /// BGRA8, as the core decodes it.
    private static func image(_ f: ScreenImage) -> CGImage? {
        let w = Int(f.width), h = Int(f.height)
        guard w > 0, h > 0, f.pixels.count >= w * h * 4, let provider = CGDataProvider(data: f.pixels as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB(),
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

extension AppStore {
    /// Read-only lookup of a computer's live screen feed (safe to call from `body`).
    func screenFeed(_ cid: String) -> ScreenFeed? { workspaces[cid]?.screen }

    func ensureScreen(_ cid: String) -> ScreenFeed { workspace(cid).ensureScreen() }
}

/// The live picture; once you've taken over, drag moves the pointer and a tap clicks.
struct LiveScreenView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    /// The island's thumbnail: the picture only, no words.
    var compact = false

    var body: some View {
        let feed = store.screenFeed(cid)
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
            if !compact { store.attachScreen(cid) }
        }
        .onDisappear { if !compact { store.screenFeed(cid)?.detach() } }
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
