import Foundation
import CoreGraphics
import Observation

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

    private func control(_ enabled: Bool) -> Bool { live?.enableInput(enabled: enabled) == true }
    @ObservationIgnored private var live: LiveScreen?
    @ObservationIgnored private var listener: ScreenListener?
    @ObservationIgnored private var users = 0
    @ObservationIgnored private var delayedClose: Task<Void, Never>?
    @ObservationIgnored private var revoked = false
    @ObservationIgnored private var generation = 0
    private(set) var inputEnabled = false

    func enableInput(remote: Bool) {
        guard !revoked, !inputEnabled, !remote || control(true) else { return }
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

    func attach(_ screenService: any ScreenService, target: MachineTarget) {
        guard !revoked, target.id == cid else { return }
        delayedClose?.cancel()
        delayedClose = nil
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
        live = try? screenService.openScreen(target: target, rgba: false, events: l)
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
        guard users > 0 else { return }
        users -= 1
        guard users == 0 else { return }
        releaseInput()
        delayedClose = Task { @MainActor [weak self] in
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            guard let self, !Task.isCancelled, self.users == 0 else { return }
            self.close()
        }
    }

    /// A retired workspace must release even its last still image.
    func revoke() {
        revoked = true
        close()
        poster = nil
        keyboardDraft = ""
        pointer = ScreenPointer()
        size = .zero
    }

    func close() {
        delayedClose?.cancel()
        delayedClose = nil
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

extension AppStore {
    /// Read-only lookup of a computer's live screen feed (safe to call from `body`).
    func screenFeed(_ cid: String) -> ScreenFeed? { workspaces[cid]?.screen }

    func ensureScreen(_ cid: String) -> ScreenFeed { workspace(cid).ensureScreen() }
}
