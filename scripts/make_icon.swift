import AppKit
import CoreGraphics

// Renders the 1024x1024 IsMe app icon as PNG: a sage rounded tile, a warm
// lightning bolt behind an italic "IsMe" wordmark and a small "by" tag in the
// bottom-right corner.
// Usage: swift make_icon.swift <out.png>

let args = CommandLine.arguments
let outPath = args.count > 1 ? args[1] : "icon_1024.png"
let size = 1024

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

let canvas = NSRect(x: 0, y: 0, width: size, height: size)
NSColor.clear.setFill()
canvas.fill()

func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> NSColor {
    NSColor(calibratedRed: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
}

// macOS-style icon grid: 824pt tile inside 1024pt canvas.
let tile = NSRect(x: 100, y: 100, width: 824, height: 824)
let tilePath = NSBezierPath(roundedRect: tile, xRadius: 188, yRadius: 188)

// Soft drop shadow under the tile.
let shadow = NSShadow()
shadow.shadowColor = NSColor(calibratedWhite: 0.08, alpha: 0.28)
shadow.shadowBlurRadius = 44
shadow.shadowOffset = NSSize(width: 0, height: -16)
NSGraphicsContext.saveGraphicsState()
shadow.set()
rgb(47, 122, 95).setFill()
tilePath.fill()
NSGraphicsContext.restoreGraphicsState()

// Sage gradient background.
let top = rgb(96, 180, 144)
let bottom = rgb(32, 108, 84)
NSGraphicsContext.saveGraphicsState()
tilePath.addClip()
NSGradient(starting: top, ending: bottom)!.draw(in: tile, angle: -65)

// Subtle radial glow behind the bolt.
let glowCenter = NSPoint(x: 512, y: 560)
let glow = NSGradient(
    starting: rgb(255, 255, 255, 0.22), ending: rgb(255, 255, 255, 0.0))!
glow.draw(
    fromCenter: glowCenter, radius: 0,
    toCenter: glowCenter, radius: 470,
    options: [])

// --- Lightning bolt (behind the wordmark) ---
let bolt = NSBezierPath()
bolt.move(to: NSPoint(x: 596, y: 868))
bolt.line(to: NSPoint(x: 336, y: 468))
bolt.line(to: NSPoint(x: 494, y: 468))
bolt.line(to: NSPoint(x: 418, y: 162))
bolt.line(to: NSPoint(x: 704, y: 548))
bolt.line(to: NSPoint(x: 536, y: 548))
bolt.close()

NSGraphicsContext.saveGraphicsState()
let boltShadow = NSShadow()
boltShadow.shadowColor = rgb(12, 58, 46, 0.35)
boltShadow.shadowBlurRadius = 26
boltShadow.shadowOffset = NSSize(width: 0, height: -10)
boltShadow.set()
let boltGradient = NSGradient(starting: rgb(255, 232, 150, 0.92), ending: rgb(242, 168, 58, 0.88))!
boltGradient.draw(in: bolt, angle: -80)
NSGraphicsContext.restoreGraphicsState()

// Inner rim highlight around the tile.
tilePath.lineWidth = 6
rgb(255, 255, 255, 0.18).setStroke()
let inner = NSBezierPath(roundedRect: tile.insetBy(dx: 5, dy: 5), xRadius: 183, yRadius: 183)
inner.stroke()

// --- Italic "IsMe" wordmark ---
let wordFont = NSFont(name: "HelveticaNeue-BoldItalic", size: 236)
    ?? NSFont.boldSystemFont(ofSize: 236)
let word = NSAttributedString(
    string: "IsMe",
    attributes: [
        .font: wordFont,
        .foregroundColor: rgb(255, 255, 255, 0.98),
        .kern: -4.0,
    ])
let wordSize = word.size()
let ctx = NSGraphicsContext.current!.cgContext
ctx.saveGState()
// Shear around the baseline to enforce a right-leaning italic even if the
// fallback font has no true italic face.
let baselineY: CGFloat = 424
let shear: CGFloat = 0.18
ctx.translateBy(x: 512 - wordSize.width / 2, y: baselineY)
ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: shear, d: 1, tx: 0, ty: 0))
let wordShadow = NSShadow()
wordShadow.shadowColor = rgb(10, 48, 38, 0.55)
wordShadow.shadowBlurRadius = 22
wordShadow.shadowOffset = NSSize(width: 0, height: -8)
wordShadow.set()
word.draw(at: NSPoint(x: 0, y: 0))
ctx.restoreGState()

// --- Small "by" signature in the bottom-right corner ---
let byFont = NSFont(name: "HelveticaNeue-Medium", size: 56)
    ?? NSFont.systemFont(ofSize: 56, weight: .medium)
let by = NSAttributedString(
    string: "by",
    attributes: [
        .font: byFont,
        .foregroundColor: rgb(255, 255, 255, 0.86),
        .kern: 1.5,
    ])
let bySize = by.size()
let byX = tile.maxX - bySize.width - 54
let byY = tile.minY + 50
NSGraphicsContext.saveGraphicsState()
let byShadow = NSShadow()
byShadow.shadowColor = rgb(10, 48, 38, 0.45)
byShadow.shadowBlurRadius = 8
byShadow.shadowOffset = NSSize(width: 0, height: -3)
byShadow.set()
by.draw(at: NSPoint(x: byX, y: byY))
NSGraphicsContext.restoreGraphicsState()

NSGraphicsContext.restoreGraphicsState()

let png = rep.representation(using: .png, properties: [:])!
try! png.write(to: URL(fileURLWithPath: outPath))
print("wrote \(outPath)")
