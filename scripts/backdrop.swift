// Puts plain grey behind where the launcher's panel opens, so its glass blurs the same thing in
// every screenshot rather than whatever is behind it. Runs until killed.
//
// It covers only the panel's area, with a margin for the blur, and never becomes the active
// app, so the app in front keeps the keyboard and the rest of the screen stays in view; the
// panel, a floating window, shows above it.

import AppKit

// Where `summon` in macos/Sources/Launcher/main.swift places the panel: 640 wide, centred, its
// top 180 below the top of the main screen's visible area. 760 tall leaves room for a detail.
let margin: CGFloat = 40
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
guard let screen = NSScreen.main else { exit(1) }
let visible = screen.visibleFrame
let top = visible.maxY - 180 + margin
let height: CGFloat = 760
let window = NSWindow(
    contentRect: NSRect(x: visible.midX - 320 - margin, y: top - height, width: 640 + margin * 2, height: height),
    styleMask: .borderless, backing: .buffered, defer: false
)
window.backgroundColor = NSColor(white: 0.5, alpha: 1)
window.level = .normal
window.ignoresMouseEvents = true
window.orderFrontRegardless()
signal(SIGTERM) { _ in exit(0) }
signal(SIGINT) { _ in exit(0) }
withExtendedLifetime(window) { app.run() }
