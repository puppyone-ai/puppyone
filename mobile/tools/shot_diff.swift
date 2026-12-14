// Compares two screenshots below a top crop (the status bar) and prints the share of changed pixels.
//
//   shot_diff <new.png> <baseline.png> <crop-top-px> <max-percent>
//
// A pixel counts as changed when any channel differs by more than 16. Exits 1 when the share of
// changed pixels is above <max-percent>, or when the images differ in size.

import CoreGraphics
import Foundation
import ImageIO

func rgba(_ path: String) -> (pixels: [UInt8], width: Int, height: Int)? {
    let url = URL(fileURLWithPath: path) as CFURL
    guard let source = CGImageSourceCreateWithURL(url, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        return nil
    }
    let width = image.width
    let height = image.height
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
        guard let context = CGContext(
            data: buffer.baseAddress,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            return false
        }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    return drawn ? (pixels, width, height) : nil
}

let args = CommandLine.arguments
guard args.count == 5, let cropTop = Int(args[3]), let maxPercent = Double(args[4]) else {
    FileHandle.standardError.write(Data("usage: shot_diff <new.png> <baseline.png> <crop-top-px> <max-percent>\n".utf8))
    exit(2)
}
guard let fresh = rgba(args[1]), let base = rgba(args[2]) else {
    print("unreadable image")
    exit(1)
}
guard fresh.width == base.width, fresh.height == base.height, cropTop < fresh.height else {
    print("size differs: \(fresh.width)x\(fresh.height) vs \(base.width)x\(base.height)")
    exit(1)
}

// The first row in the bitmap buffer is the top of the picture, so skip `cropTop` rows from the start.
let rowBytes = fresh.width * 4
let comparedRows = fresh.height - cropTop
var changed = 0
for row in cropTop..<fresh.height {
    let start = row * rowBytes
    var x = start
    while x < start + rowBytes {
        let d0 = abs(Int(fresh.pixels[x]) - Int(base.pixels[x]))
        let d1 = abs(Int(fresh.pixels[x + 1]) - Int(base.pixels[x + 1]))
        let d2 = abs(Int(fresh.pixels[x + 2]) - Int(base.pixels[x + 2]))
        if max(d0, d1, d2) > 16 {
            changed += 1
        }
        x += 4
    }
}
let percent = 100 * Double(changed) / Double(fresh.width * comparedRows)
print(String(format: "%.3f%%", percent))
exit(percent > maxPercent ? 1 : 0)
