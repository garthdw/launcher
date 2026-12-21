import AppKit
import ApplicationServices

/// The Accessibility permission, which moving windows and pasting need. Missing, the system's
/// prompt shows once, and later attempts explain how to turn it on.
@MainActor
final class Accessibility {
    private var prompted = false
    private var explaining = false

    var isTrusted: Bool { AXIsProcessTrusted() }

    /// The system's prompt the first time, then an alert saying `message` and `detail`.
    func ask(_ message: String, _ detail: String) {
        if prompted { explain(message, detail) } else { prompt() }
    }

    /// An alert offering to open System Settings, or the system's prompt if it hasn't shown yet.
    func explain(_ message: String, _ detail: String) {
        // Hotkeys still arrive while the alert is up; one alert is enough.
        guard !explaining else { return }
        explaining = true
        defer { explaining = false }
        let response = showAlert(message, detail, buttons: ["Open System Settings", "Cancel"])
        guard response == .alertFirstButtonReturn else { return }
        if !prompted {
            prompt()
        } else if let settings = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(settings)
        }
    }

    /// Lists Launcher, switched off, under Accessibility and shows the system's prompt. The key is
    /// `kAXTrustedCheckOptionPrompt`'s value: Swift 6 rejects reading that global var.
    private func prompt() {
        prompted = true
        AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt": true] as CFDictionary)
    }
}
