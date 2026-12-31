import CoreGraphics
import Foundation
import os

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
