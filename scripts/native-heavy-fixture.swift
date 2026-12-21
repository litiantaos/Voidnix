import AppKit
import ImageIO

// 同一张合成 4K 测试卡，单独进程准备。
let ctx = CGContext(
  data: nil, width: 3840, height: 2160, bitsPerComponent: 8, bytesPerRow: 0,
  space: CGColorSpace(name: CGColorSpace.sRGB)!,
  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
for y in 0..<216 {
  ctx.setFillColor(red: CGFloat(y) / 216, green: 0.5, blue: 1 - CGFloat(y) / 216, alpha: 1)
  ctx.fill(CGRect(x: 0, y: y * 10, width: 3840, height: 10))
}
// 低压缩率合成样本，每个像素一个独立的通道，其他通道保持渐变。
var state: UInt32 = 173
let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
for n in 0..<(3840 * 2160) {
  state = state &* 1_664_525 &+ 1_013_904_223
  pixels[n * 4 + 1] = UInt8(truncatingIfNeeded: state >> 24)
}
let url = URL(fileURLWithPath: CommandLine.arguments[1])
let writer = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil)!
CGImageDestinationAddImage(writer, ctx.makeImage()!, nil)
precondition(CGImageDestinationFinalize(writer))
