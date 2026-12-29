import Foundation

/// What a command of the launcher's own binary printed. Some work has to be the launcher's: macOS
/// ties a login item, and access to a keychain item, to the app that asks, which here would be
/// the settings window.
struct LauncherCommand {
    let succeeded: Bool
    let output: String
    let problem: String

    /// Runs `Launcher` with `arguments`, and `input` on its stdin.
    static func run(_ arguments: [String], input: String = "") throws -> LauncherCommand {
        let process = Process()
        // This app is in the launcher's `Contents/Helpers`.
        process.executableURL = Bundle.main.bundleURL.appending(path: "../../MacOS/Launcher").standardizedFileURL
        process.arguments = arguments
        let (stdin, output, problem) = (Pipe(), Pipe(), Pipe())
        process.standardInput = stdin
        process.standardOutput = output
        process.standardError = problem
        // Else a command that ends without reading its input would end this app with SIGPIPE.
        _ = fcntl(stdin.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        try process.run()
        // A command that didn't read it says why itself.
        try? stdin.fileHandleForWriting.write(contentsOf: Data(input.utf8))
        try stdin.fileHandleForWriting.close()
        // A few lines at most, so neither pipe fills while the other is read.
        let (printed, failure) = try (text(output), text(problem))
        process.waitUntilExit()
        return LauncherCommand(succeeded: process.terminationStatus == 0, output: printed, problem: failure)
    }

    private static func text(_ pipe: Pipe) throws -> String {
        let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
        return String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
