import LauncherFFI
import ServiceManagement
import SettingsFile
import SwiftUI

/// Whether the launcher opens at login, as its `login` command says.
private struct LoginItem {
    let registered: Bool
    /// What to do when it's registered but turned off in System Settings.
    let approval: String?

    /// Runs `login on`, `login off` or `login status`.
    static func run(_ command: String) throws -> LoginItem {
        let login = try LauncherCommand.run(["login", command])
        let lines = login.output.split(separator: "\n", maxSplits: 1).map(String.init)
        let approval = lines.first == "requires approval" ? lines.last : nil
        // `login on` fails when it still needs approval, which the field explains.
        guard login.succeeded || command == "on" && approval != nil else {
            throw LauncherError.Failed(reason: login.problem.isEmpty ? "macOS says launch at login is \(lines.first ?? "unchanged")." : login.problem)
        }
        return LoginItem(registered: approval != nil || lines.first == "enabled", approval: approval)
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
