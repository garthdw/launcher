import AppKit
import LauncherFFI

extension Icon {
    /// A file's or the launcher's own icon, an image, a colour's swatch, or an SF Symbol for the other kinds
    /// the core names, shown `side` points square.
    @MainActor
    public func image(side: CGFloat) -> NSImage {
        switch self {
        case let .file(path): fileIcon(path, side: side)
        case let .image(path): picture(path, template: false, side: side) ?? Icon.plugin.image(side: side)
        case let .template(path): picture(path, template: true, side: side) ?? Icon.plugin.image(side: side)
        case .calculator: symbol("plus.forwardslash.minus", side: side)
        case .conversion: symbol("arrow.left.arrow.right", side: side)
        case .token: symbol("key.horizontal", side: side)
        case .clock: symbol("clock", side: side)
        case .search: symbol("magnifyingglass", side: side)
        case .warning: symbol("exclamationmark.triangle", side: side)
        case .code: symbol("chevron.left.forwardslash.chevron.right", side: side)
        case .plugin: symbol("puzzlepiece.extension", side: side)
        case .launcher: fileIcon(Bundle.main.bundlePath, side: side)
        case .settings: symbol("gearshape", side: side)
        case .apps: symbol("square.grid.2x2", side: side)
        case .systemSettings: symbol("switch.2", side: side)
        case .window: symbol("macwindow", side: side)
        case let .colour(red, green, blue, alpha):
            swatch(NSColor(srgbRed: CGFloat(red) / 255, green: CGFloat(green) / 255,
                           blue: CGFloat(blue) / 255, alpha: CGFloat(alpha) / 255), side: side)
        }
    }

    /// A rounded square the size of a symbol, its border keeping white and clear colours in view.
    /// Drawn when shown, so the border follows light and dark mode.
    private func swatch(_ colour: NSColor, side: CGFloat) -> NSImage {
        NSImage(size: NSSize(width: side, height: side), flipped: false) { bounds in
            let inset = 4.5 * side / 28
            let radius = 5 * side / 28
            let square = NSBezierPath(
                roundedRect: bounds.insetBy(dx: inset, dy: inset), xRadius: radius, yRadius: radius
            )
            colour.setFill()
            square.fill()
            NSColor.separatorColor.setStroke()
            square.lineWidth = 1
            square.stroke()
            return true
        }
    }

    /// The image in a PNG or SVG file, fitted in a square: `side` points wide in its own colours,
    /// or the size of a symbol as a template. A PNG is decoded at the size it's drawn, however
    /// large it is.
    @MainActor
    private func picture(_ path: String, template: Bool, side: CGFloat) -> NSImage? {
        let image: NSImage
        if path.lowercased().hasSuffix(".svg") {
            guard let vector = NSImage(contentsOfFile: path) else { return nil }
            image = vector
        } else {
            let options = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: side * sharpestScale,
            ] as CFDictionary
            guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
                  let bitmap = CGImageSourceCreateThumbnailAtIndex(source, 0, options)
            else { return nil }
            image = NSImage(cgImage: bitmap, size: NSSize(width: bitmap.width, height: bitmap.height))
        }
        let longest = max(image.size.width, image.size.height)
        guard longest > 0 else { return nil }
        let scale = (template ? 22 * side / 28 : side) / longest
        image.size = NSSize(width: image.size.width * scale, height: image.size.height * scale)
        image.isTemplate = template
        return image
    }

    @MainActor
    private var sharpestScale: CGFloat {
        NSScreen.screens.map(\.backingScaleFactor).max() ?? 2
    }

    /// The file's icon without representations of more than twice the pixels `side` points take
    /// on the sharpest screen. NSImageView prepares the one it picks off the main thread, and for
    /// some apps' icons renders a 4 MB bitmap, whose pages the allocator keeps after freeing it.
    @MainActor
    private func fileIcon(_ path: String, side: CGFloat) -> NSImage {
        let icon = NSWorkspace.shared.icon(forFile: path)
        let pixels = side * sharpestScale
        let small = icon.representations.filter { CGFloat($0.pixelsWide) < 2 * pixels }
        guard !small.isEmpty else { return icon }
        let image = NSImage(size: NSSize(width: side, height: side))
        image.addRepresentations(small)
        return image
    }

    private func symbol(_ name: String, side: CGFloat) -> NSImage {
        NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 18 * side / 28, weight: .medium)) ?? NSImage()
    }
}
