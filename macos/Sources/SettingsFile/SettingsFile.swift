import AppKit
import LauncherFFI

/// Posted by the settings window after it writes a setting; the launcher reads its settings again,
/// restarting only what the change needs.
public let reloadSettingsNotification = Notification.Name("dev.dewet.launcher.reload")

/// Posted by the settings window while it records a hotkey, so a key the launcher holds reaches
/// it rather than acting; `resumeHotkeysNotification` follows when it stops.
public let pauseHotkeysNotification = Notification.Name("dev.dewet.launcher.hotkeys.pause")
public let resumeHotkeysNotification = Notification.Name("dev.dewet.launcher.hotkeys.resume")

/// Posted by the launcher to have a settings window already open show the marketplace, as
/// `browsePluginsArgument` does for one it starts.
public let browsePluginsNotification = Notification.Name("dev.dewet.launcher.plugins.browse")
public let browsePluginsArgument = "--browse-plugins"

/// Tells the launcher, or its settings window, in its own process.
public func post(_ name: Notification.Name) {
    DistributedNotificationCenter.default().postNotificationName(name, object: nil, userInfo: nil, deliverImmediately: true)
}

/// The settings window's, as `scripts/bundle` writes it, so the launcher can resume its hotkeys
/// when the window quits while recording.
public let settingsBundleIdentifier = "dev.dewet.launcher.settings"

/// Why the config file can't be opened, as a message.
public struct SettingsFileProblem: Error {
    public let reason: String
}

/// The core's message for an error it threw.
public func reason(_ error: any Error) -> String {
    if case let LauncherError.Failed(reason) = error { reason } else { "\(error)" }
}

/// The config file, written first when there's none, and the app to edit it in: the one that
/// opens `.toml` files, else TextEdit.
public func settingsFileEditor() throws(SettingsFileProblem) -> (file: URL, editor: URL) {
    let file: URL
    do {
        file = try URL(fileURLWithPath: settingsFile())
    } catch {
        throw SettingsFileProblem(reason: reason(error))
    }
    let workspace = NSWorkspace.shared
    guard let editor = workspace.urlForApplication(toOpen: file)
        ?? workspace.urlForApplication(withBundleIdentifier: "com.apple.TextEdit")
    else { throw SettingsFileProblem(reason: "No app opens \(file.path).") }
    return (file, editor)
}
