import AppKit

/// Opens the settings window, `Launcher Settings.app` inside this bundle: an app of its own, so the
/// launcher never loads SwiftUI, opened through LaunchServices, which brings it to the front, or the
/// copy already open. False when it can't be opened.
func openSettings() -> Bool {
    NSWorkspace.shared.open(Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/Launcher Settings.app"))
}

/// Runs `settings`, which opens the settings window: `nil` when `arguments` aren't it, so the UI
/// starts; else the exit status.
func settingsCommand(_ arguments: [String]) -> Int32? {
    guard arguments.first == "settings" else { return nil }
    guard arguments.count == 1 else {
        log("usage: settings\n  opens the settings window")
        return 64
    }
    guard openSettings() else {
        log("can't open the settings window from \(Bundle.main.bundlePath)")
        return 1
    }
    return 0
}
