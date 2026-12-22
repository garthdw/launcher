import Foundation
import LauncherFFI

/// Prints help when `arguments` ask for it, for the app or one of its commands: `nil` when they
/// don't, so the UI starts; else the exit status.
func helpCommand(_ arguments: [String]) -> Int32? {
    let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
    guard let text = help(arguments: arguments, version: version ?? "(unbundled)", log: logPath, commands: [
        ShellCommand(usage: "login on|off|status", description: "open this copy at login, or say whether it does"),
        ShellCommand(usage: "settings", description: "open the settings window"),
    ]) else { return nil }
    print(text, terminator: "")
    return 0
}
