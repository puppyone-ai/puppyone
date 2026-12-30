import CoreImage
import Foundation
import os
import VideoToolbox

/// One serial decoder per screen. Never drop an encoded reference frame to coalesce UI work.
final class VideoDecoder {
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    private var sps = Data()
    private var pps = Data()
    private var run: UInt64 = 0
    private let context = CIContext(options: [.cacheIntermediates: false])

    deinit { reset() }

    private func reset() {
        if let session { VTDecompressionSessionInvalidate(session) }
        session = nil
        format = nil
    }

    static func units(_ data: Data) -> [Data] {
        var start: Int?
        var result: [Data] = []
        var zeros = 0
        for (i, byte) in data.enumerated() {
            if byte == 1 && zeros >= 2 {
                if let start, i - zeros > start { result.append(data.subdata(in: start..<(i - zeros))) }
                start = i + 1
            }
            zeros = byte == 0 ? zeros + 1 : 0
        }
        if let start, start < data.count { result.append(data.subdata(in: start..<data.count)) }
        return result
    }

    private func configure() -> Bool {
        guard !sps.isEmpty, !pps.isEmpty else { return false }
        var desc: CMVideoFormatDescription?
        let status = sps.withUnsafeBytes { a in
            pps.withUnsafeBytes { b in
                let pointers = [a.bindMemory(to: UInt8.self).baseAddress!, b.bindMemory(to: UInt8.self).baseAddress!]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator: nil, parameterSetCount: 2,
                    parameterSetPointers: pointers, parameterSetSizes: [a.count, b.count], nalUnitHeaderLength: 4, formatDescriptionOut: &desc)
            }
        }
        guard status == noErr, let desc else { return false }
        let attrs = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as CFDictionary
        guard VTDecompressionSessionCreate(allocator: nil, formatDescription: desc, decoderSpecification: nil,
            imageBufferAttributes: attrs, outputCallback: nil, decompressionSessionOut: &session) == noErr else { return false }
        format = desc
        return true
    }

    func image(_ data: Data, generation: UInt64) -> CGImage? {
        guard generation >= run else { return nil }
        if generation != run {
            reset()
            sps = Data()
            pps = Data()
            run = generation
        }
        var bytes = Data()
        for unit in Self.units(data) {
            switch unit[0] & 31 {
            case 7:
                if unit != sps { reset() }
                sps = unit
            case 8:
                if unit != pps { reset() }
                pps = unit
            default:
                var length = UInt32(unit.count).bigEndian
                withUnsafeBytes(of: &length) { bytes.append(contentsOf: $0) }
                bytes.append(unit)
            }
        }
        guard !bytes.isEmpty, session != nil || configure(), let session, let format else { return nil }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: bytes.count,
            blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: bytes.count, flags: 0,
            blockBufferOut: &block) == noErr, let block else { return nil }
        let copied = bytes.withUnsafeBytes { buffer in
            CMBlockBufferReplaceDataBytes(with: buffer.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: buffer.count)
        }
        var sample: CMSampleBuffer?
        var length = bytes.count
        guard copied == noErr, CMSampleBufferCreateReady(allocator: nil, dataBuffer: block, formatDescription: format,
            sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil, sampleSizeEntryCount: 1,
            sampleSizeArray: &length, sampleBufferOut: &sample) == noErr, let sample else { return nil }
        let output = OSAllocatedUnfairLock<CGImage?>(initialState: nil)
        let status = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) { [context] code, _, buffer, _, _ in
            guard code == noErr, let buffer else { return }
            let image = CIImage(cvPixelBuffer: buffer)
            output.withLock { $0 = context.createCGImage(image, from: image.extent) }
        }
        guard status == noErr else {
            reset()
            return nil
        }
        return output.withLock { $0 }
    }
}
