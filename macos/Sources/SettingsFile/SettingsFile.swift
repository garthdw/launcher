import AppKit
import LauncherFFI

/// Posted by the settings window after it writes a setting; the launcher reads its settings again,
/// restarting only what the change needs.
public let reloadSettingsNotification = Notification.Name("dev.dewet.launcher.reload")

/// Why the config file can't be opened, as a message.
public struct SettingsFileProblem: Error {
    public let reason: String
}

/// The config file, written first when there's none, and the app to edit it in: the one that
/// opens `.toml` files, else TextEdit.
public func settingsFileEditor() throws(SettingsFileProblem) -> (file: URL, editor: URL) {
    let file: URL
    do {
        file = try URL(fileURLWithPath: settingsFile())
    } catch let SettingsFileError.Unavailable(reason) {
        throw SettingsFileProblem(reason: reason)
    } catch {
        throw SettingsFileProblem(reason: "\(error)")
    }
    let workspace = NSWorkspace.shared
    guard let editor = workspace.urlForApplication(toOpen: file)
        ?? workspace.urlForApplication(withBundleIdentifier: "com.apple.TextEdit")
    else { throw SettingsFileProblem(reason: "No app opens \(file.path).") }
    return (file, editor)
}
