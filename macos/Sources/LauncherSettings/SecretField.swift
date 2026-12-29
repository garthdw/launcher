import LauncherFFI
import SettingsFile
import SwiftUI

/// A secret such as an API token, which the keychain keeps rather than config.toml: says whether
/// one is stored, without reading it, and replaces or removes it.
struct SecretField: View {
    let title: String
    /// Its name in the keychain, such as `kagi.token`.
    let name: String
    @State private var draft = ""
    @State private var stored = false
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            LabeledContent(title) {
                HStack {
                    SecureField(title, text: $draft, prompt: Text(stored ? "Stored in the keychain" : "Not set"))
                        .labelsHidden()
                        .textFieldStyle(.roundedBorder)
                        .onSubmit(save)
                    // Not when the field loses focus, as others do: a stored secret can't be read
                    // back, so a stray edit would lose it.
                    Button("Save", action: save).disabled(draft.isEmpty)
                    if stored {
                        Button("Remove") { run("remove") }
                    }
                }
                .disabled(busy)
            }
            if let problem {
                Text(problem).font(.caption).foregroundStyle(.red).textSelection(.enabled)
            }
        }
        .onAppear(perform: refresh)
        // `secret set` in a terminal may have changed it while this app was in the background.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            refresh()
        }
    }

    private func save() {
        if !draft.isEmpty { run("set", input: draft) }
    }

    /// Runs a `secret` command, and keeps the draft when it fails.
    private func run(_ command: String, input: String = "") {
        busy = true
        Task {
            let result = await offMain { [name] in try LauncherCommand.run(["secret", command, name], input: input) }
            busy = false
            refresh()
            switch result {
            case let .success(command) where command.succeeded: draft = ""
            case let .success(command): problem = command.problem
            case let .failure(error): problem = reason(error)
            }
        }
    }

    private func refresh() {
        do {
            stored = try secretIsStored(name: name)
            problem = nil
        } catch {
            problem = reason(error)
        }
    }
}
