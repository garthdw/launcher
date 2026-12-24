import LauncherFFI
import ServiceManagement
import SettingsFile
import SwiftUI

/// Whether the launcher opens at login, as its `login` command says. macOS registers the app that
/// asks, which here would be the settings window, so the launcher's own binary has to.
private struct LoginItem {
    let registered: Bool
    /// What to do when it's registered but turned off in System Settings.
    let approval: String?

    /// Runs `login on`, `login off` or `login status`.
    static func run(_ command: String) throws -> LoginItem {
        let process = Process()
        // This app is in the launcher's `Contents/Helpers`.
        process.executableURL = Bundle.main.bundleURL.appending(path: "../../MacOS/Launcher").standardizedFileURL
        process.arguments = ["login", command]
        let (output, problem) = (Pipe(), Pipe())
        process.standardOutput = output
        process.standardError = problem
        try process.run()
        // A few lines at most, so neither pipe fills while the other is read.
        let lines = try text(output).split(separator: "\n", maxSplits: 1).map(String.init)
        let failure = try text(problem)
        process.waitUntilExit()
        let approval = lines.first == "requires approval" ? lines.last : nil
        // `login on` fails when it still needs approval, which the field explains.
        guard process.terminationStatus == 0 || command == "on" && approval != nil else {
            throw LauncherError.Failed(reason: failure.isEmpty ? "macOS says launch at login is \(lines.first ?? "unchanged")." : failure)
        }
        return LoginItem(registered: approval != nil || lines.first == "enabled", approval: approval)
    }

    private static func text(_ pipe: Pipe) throws -> String {
        let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
        return String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// Launch at login, which macOS keeps rather than config.toml, so the core's form doesn't have it.
struct LoginItemField: View {
    @State private var on = false
    @State private var approval: String?
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // Closures, as for `FieldView`'s picker.
            Toggle("Launch at login", isOn: Binding(get: { on }, set: { set($0) }))
                .disabled(busy)
            Description(text: "Opens Launcher when you log in. macOS keeps this, not config.toml.")
                .font(.caption)
                .foregroundStyle(.secondary)
            if let approval {
                Text(approval).font(.caption).foregroundStyle(.orange)
                Button("Open Login Items") { SMAppService.openSystemSettingsLoginItems() }
            }
            if let problem {
                Text(problem).font(.caption).foregroundStyle(.red).textSelection(.enabled)
            }
        }
        .task { await refresh() }
        // System Settings may have changed it while this app was in the background.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await refresh() }
        }
    }

    private func set(_ wanted: Bool) {
        // Shown at once, then as macOS has it.
        on = wanted
        Task {
            let failure = await run(wanted ? "on" : "off")
            if failure != nil {
                on = !wanted
                await refresh()
            }
            // After refreshing, which clears the problem.
            problem = failure
        }
    }

    private func refresh() async {
        // A change under way reports the state it ends in.
        guard !busy else { return }
        problem = await run("status")
    }

    /// Runs a `login` command and shows the state it leaves; returns why it failed.
    private func run(_ command: String) async -> String? {
        busy = true
        defer { busy = false }
        switch await offMain({ try LoginItem.run(command) }) {
        case let .success(item):
            on = item.registered
            approval = item.approval
            return nil
        case let .failure(error):
            return reason(error)
        }
    }
}
