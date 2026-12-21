// Puts plain grey behind where the launcher's panel opens, so its glass blurs the same thing in
// every screenshot rather than whatever is behind it. Runs until killed.
//
// It covers only the panel's area, with a margin for the blur, and never becomes the active
// app, so the app in front keeps the keyboard and the rest of the screen stays in view; the
// panel, a floating window, shows above it.
//
// `backdrop status TEXT` shows TEXT, such as a script's progress, in the margin above the panel,
// where the glass can't blur it into a screenshot.

import AppKit

let statusFile = URL(fileURLWithPath: CommandLine.arguments[0])
    .deletingLastPathComponent().appendingPathComponent("backdrop-status")

if CommandLine.arguments.dropFirst().first == "status" {
    let text = CommandLine.arguments.dropFirst(2).joined(separator: " ")
    do {
        try text.write(to: statusFile, atomically: true, encoding: .utf8)
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("backdrop: can't write the status: \(error)\n".utf8))
        exit(1)
    }
}

func readStatus() -> String {
    (try? String(contentsOf: statusFile, encoding: .utf8)) ?? ""
}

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

// Only in the margin above the panel, which never covers it.
let label = NSTextField(labelWithString: "")
label.font = .monospacedDigitSystemFont(ofSize: 13, weight: .medium)
label.textColor = NSColor(white: 0.15, alpha: 1)
label.frame = NSRect(x: margin, y: height - margin + 10, width: 640, height: 20)
window.contentView?.addSubview(label)
// Each new status starts a step, so it comes in front of any window raised since the last one.
let timer = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { _ in
    MainActor.assumeIsolated {
        let status = readStatus()
        guard status != label.stringValue else { return }
        label.stringValue = status
        window.orderFrontRegardless()
    }
}

window.orderFrontRegardless()
// The status goes when the backdrop does, not when it starts: a script sets its first status as
// soon as it has started the backdrop, which may not have read it yet.
let statusPath = strdup(statusFile.path)
for exiting in [SIGTERM, SIGINT] {
    signal(exiting) { _ in
        unlink(statusPath)
        _exit(0)
    }
}
withExtendedLifetime((window, timer)) { app.run() }
