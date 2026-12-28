// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import Foundation

func runTool(_ executable: String, _ arguments: [String]) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    try! process.run()
    process.waitUntilExit()
    if process.terminationStatus != 0 {
        FileHandle.standardError.write("Tool failed: \(executable) \(arguments)\n".data(using: .utf8)!)
        exit(process.terminationStatus)
    }
}

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write("Usage: RenderIcon <output.icns>\n".data(using: .utf8)!)
    exit(2)
}

let outputURL = URL(fileURLWithPath: CommandLine.arguments[1])
let fm = FileManager.default
let tempDir = fm.temporaryDirectory.appendingPathComponent("bhv3-icon-\(UUID().uuidString)", isDirectory: true)
try fm.createDirectory(at: tempDir, withIntermediateDirectories: true)
defer { try? fm.removeItem(at: tempDir) }

let masterPNG = tempDir.appendingPathComponent("master.png")
let iconSize: CGFloat = 1024
let image = NSImage(size: NSSize(width: iconSize, height: iconSize))
image.lockFocus()

let canvas = NSRect(x: 52, y: 52, width: 920, height: 920)
let backgroundPath = NSBezierPath(roundedRect: canvas, xRadius: 205, yRadius: 205)
let gradient = NSGradient(colors: [
    NSColor(srgbRed: 0.18, green: 0.50, blue: 0.96, alpha: 1.0),
    NSColor(srgbRed: 0.06, green: 0.21, blue: 0.50, alpha: 1.0)
])!
gradient.draw(in: backgroundPath, angle: -55)

NSColor.white.withAlphaComponent(0.16).setStroke()
backgroundPath.lineWidth = 6
backgroundPath.stroke()

let innerBattery = NSBezierPath(roundedRect: NSRect(x: 310, y: 170, width: 404, height: 616), xRadius: 52, yRadius: 52)
NSGraphicsContext.saveGraphicsState()
innerBattery.addClip()
let fillRect = NSRect(x: 300, y: 160, width: 424, height: 335)
let fillGradient = NSGradient(colors: [
    NSColor(srgbRed: 0.25, green: 0.88, blue: 0.72, alpha: 1.0),
    NSColor(srgbRed: 0.13, green: 0.70, blue: 0.86, alpha: 1.0)
])!
fillGradient.draw(in: fillRect, angle: 0)
NSGraphicsContext.restoreGraphicsState()

NSColor.white.setFill()
let cap = NSBezierPath(roundedRect: NSRect(x: 430, y: 796, width: 164, height: 46), xRadius: 16, yRadius: 16)
cap.fill()

let outline = NSBezierPath(roundedRect: NSRect(x: 292, y: 152, width: 440, height: 652), xRadius: 68, yRadius: 68)
NSColor.white.setStroke()
outline.lineWidth = 32
outline.stroke()

let curve = NSBezierPath()
curve.move(to: NSPoint(x: 352, y: 626))
curve.curve(to: NSPoint(x: 490, y: 420), controlPoint1: NSPoint(x: 405, y: 632), controlPoint2: NSPoint(x: 425, y: 452))
curve.curve(to: NSPoint(x: 666, y: 356), controlPoint1: NSPoint(x: 550, y: 384), controlPoint2: NSPoint(x: 590, y: 360))
curve.lineCapStyle = .round
curve.lineWidth = 28
NSColor.white.setStroke()
curve.stroke()

for point in [NSPoint(x: 352, y: 626), NSPoint(x: 490, y: 420), NSPoint(x: 666, y: 356)] {
    let node = NSBezierPath(ovalIn: NSRect(x: point.x - 24, y: point.y - 24, width: 48, height: 48))
    node.fill()
}

image.unlockFocus()

guard let tiff = image.tiffRepresentation,
      let rep = NSBitmapImageRep(data: tiff),
      let png = rep.representation(using: .png, properties: [:]) else {
    FileHandle.standardError.write("Failed to render icon bitmap\n".data(using: .utf8)!)
    exit(1)
}
try png.write(to: masterPNG)

let iconset = tempDir.appendingPathComponent("AppIcon.iconset", isDirectory: true)
try fm.createDirectory(at: iconset, withIntermediateDirectories: true)
let entries: [(Int, String)] = [
    (16, "icon_16x16.png"),
    (32, "icon_16x16@2x.png"),
    (32, "icon_32x32.png"),
    (64, "icon_32x32@2x.png"),
    (128, "icon_128x128.png"),
    (256, "icon_128x128@2x.png"),
    (256, "icon_256x256.png"),
    (512, "icon_256x256@2x.png"),
    (512, "icon_512x512.png"),
    (1024, "icon_512x512@2x.png")
]
for (pixels, name) in entries {
    runTool("/usr/bin/sips", ["-z", String(pixels), String(pixels), masterPNG.path, "--out", iconset.appendingPathComponent(name).path])
}
try? fm.createDirectory(at: outputURL.deletingLastPathComponent(), withIntermediateDirectories: true)
runTool("/usr/bin/iconutil", ["-c", "icns", iconset.path, "-o", outputURL.path])
print("Generated \(outputURL.path)")
