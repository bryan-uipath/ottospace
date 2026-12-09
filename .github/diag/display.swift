// DIAG #869: the runner's displays and how fast a display link ticks.
import AppKit
import CoreVideo
import Metal

_ = NSApplication.shared
for s in NSScreen.screens {
  print("screen", s.frame, "scale", s.backingScaleFactor, "maxFPS", s.maximumFramesPerSecond, "name", s.localizedName)
}
var ids = [CGDirectDisplayID](repeating: 0, count: 8)
var n: UInt32 = 0
CGGetActiveDisplayList(8, &ids, &n)
for d in ids.prefix(Int(n)) {
  let m = CGDisplayCopyDisplayMode(d)
  print("display", d, "mode", m?.width ?? 0, "x", m?.height ?? 0, "px", m?.pixelWidth ?? 0, "refresh", m?.refreshRate ?? -1)
}
var link: CVDisplayLink?
CVDisplayLinkCreateWithActiveCGDisplays(&link)
var ticks = 0
let lock = NSLock()
CVDisplayLinkSetOutputHandler(link!) { _, _, _, _, _ in lock.lock(); ticks += 1; lock.unlock(); return kCVReturnSuccess }
CVDisplayLinkStart(link!)
Thread.sleep(forTimeInterval: 2)
CVDisplayLinkStop(link!)
print("CVDisplayLink ticks in 2 s:", ticks, "nominal", CVDisplayLinkGetNominalOutputVideoRefreshPeriod(link!))
let dev = MTLCreateSystemDefaultDevice()
print("Metal device:", dev?.name ?? "none", "lowPower", dev?.isLowPower ?? false, "headless", dev?.isHeadless ?? false)
