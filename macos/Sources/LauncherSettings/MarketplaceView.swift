import LauncherFFI
import SwiftUI

/// The plugins the marketplace lists, to install, update and remove, and to enable once revoked.
struct MarketplaceView: View {
    /// Loads the plugins again when it changes.
    let visits: Int
    /// Called once a plugin was installed, removed or enabled.
    let changed: () -> Void
    @State private var listing: MarketplaceListing?
    @State private var problem: String?
    @State private var loading = false
    @State private var search = ""
    @State private var order = MarketplaceOrder.downloads
    /// The plugin being downloaded, installed, removed or enabled.
    @State private var busy: String?
    @State private var question: Question?

    private struct Question {
        let plugin: MarketplacePlugin
        let action: PluginAction
        /// What to install or update to.
        let download: PluginDownload?
    }

    private enum PluginAction: String {
        case install = "Install"
        case update = "Update"
        case remove = "Remove"
        case enable = "Enable Anyway"

        func phrase(_ title: String) -> String {
            self == .enable ? "Enable \(title) anyway" : "\(rawValue) \(title)"
        }
    }

    var body: some View {
        Section {
            if let problem {
                HStack {
                    Label { markdown(problem) } icon: { Image(systemName: "exclamationmark.triangle") }
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                    if listing == nil {
                        Spacer()
                        Button("Try Again") { Task { await load() } }
                    }
                }
            }
            if let listing {
                let plugins = listing.plugins(text: search, order: order)
                HStack {
                    TextField("Search plugins", text: $search, prompt: Text("Search"))
                        .textFieldStyle(.roundedBorder)
                        .labelsHidden()
                    Picker("Sort by", selection: $order) {
                        Text("Most downloaded").tag(MarketplaceOrder.downloads)
                        Text("By name").tag(MarketplaceOrder.title)
                    }
                    // With its label, a grouped form stretches it over the search field.
                    .labelsHidden()
                    .fixedSize()
                    Button("Check for Updates", systemImage: "arrow.clockwise") { Task { await load() } }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .keyboardShortcut("r")
                        .help("Check for updates (⌘R)")
                        .disabled(loading || busy != nil)
                }
                ForEach(plugins, id: \.name, content: row)
                if plugins.isEmpty {
                    Text(search.isEmpty ? "No plugins yet" : "No plugins match").foregroundStyle(.secondary)
                }
            } else if problem == nil {
                ProgressView("Loading plugins…").controlSize(.small)
            }
        } header: {
            Text("Browse plugins")
        } footer: {
            Text("Every version is reviewed before it's listed, but a review can miss things.").foregroundStyle(.secondary)
        }
        .task(id: visits) { await load() }
        .confirmationDialog(
            question.map { "\($0.action.phrase($0.plugin.title))?" } ?? "",
            isPresented: Binding(get: { question != nil }, set: { if !$0 { question = nil } }),
            presenting: question
        ) { question in
            // Not the default button, so Return alone doesn't run a revoked plugin.
            Button(question.action.rawValue, role: question.action == .enable ? .destructive : nil) { run(question) }
        } message: { question in
            markdown(consequences(question))
        }
    }

    private func row(_ plugin: MarketplacePlugin) -> some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 4) {
                Text(plugin.title)
                if !plugin.description.isEmpty {
                    Description(text: plugin.description).font(.caption).foregroundStyle(.secondary)
                }
                if let revoked = plugin.revoked {
                    Label("\(plugin.turnedOff ? "Turned off, because this" : "This") version was revoked: \(revoked)", systemImage: "exclamationmark.triangle")
                        .font(.caption)
                        .foregroundStyle(.red)
                }
                HStack(spacing: 8) {
                    if let source = URL(string: plugin.source) {
                        Link("Source", destination: source).accessibilityLabel("Source of \(plugin.title)")
                    }
                    Group {
                        if plugin.available {
                            Text(plugin.downloads == 1 ? "1 download" : "\(plugin.downloads) downloads")
                        } else {
                            Text("No longer listed")
                        }
                    }
                    .foregroundStyle(.secondary)
                    if let launcher = plugin.laterLauncher {
                        Text(plugin.state == .updateAvailable ? "Update needs Launcher \(launcher)" : "Needs Launcher \(launcher)")
                            .foregroundStyle(.orange)
                    }
                }
                .font(.caption)
            }
            Spacer()
            if busy == plugin.name {
                ProgressView().controlSize(.small)
            } else {
                controls(plugin).disabled(busy != nil)
            }
        }
    }

    @ViewBuilder private func controls(_ plugin: MarketplacePlugin) -> some View {
        if plugin.turnedOff {
            button(.enable, plugin)
        }
        switch plugin.state {
        case .available:
            button(.install, plugin).disabled(plugin.laterLauncher != nil)
        case .installed:
            button(.remove, plugin)
        case .updateAvailable:
            button(.update, plugin).disabled(plugin.laterLauncher != nil)
            button(.remove, plugin)
        case .edited:
            Text("Edited").foregroundStyle(.secondary).help("You changed its files, so it can't be updated or removed here")
        case .local:
            Text("Your own").foregroundStyle(.secondary).help("A plugin of yours has this name")
        }
    }

    private func button(_ action: PluginAction, _ plugin: MarketplacePlugin) -> some View {
        Button("\(action.rawValue)…") { ask(action, plugin) }
            .accessibilityLabel(action.phrase(plugin.title))
    }

    private func consequences(_ question: Question) -> String {
        let plugin = question.plugin
        func line(_ label: String, _ items: [String]) -> [String] {
            items.isEmpty ? [] : ["\(label): \(items.joined(separator: ", "))"]
        }
        let lines = switch question.action {
        case .install, .update:
            line("Needs", plugin.requires) + line("Permissions", plugin.permissions) + [pluginWarning()]
                + (question.download.map(changes) ?? [])
        case .remove:
            ["Its settings and data stay."] + line("Also removed from fallbacks", plugin.fallbacks)
        case .enable:
            line("This version was revoked", plugin.revoked.map { [$0] } ?? []) + [pluginWarning()]
        }
        return lines.joined(separator: "\n")
    }

    private func changes(_ download: PluginDownload) -> [String] {
        let changes = download.changes()
        return changes.isEmpty ? [] : ["", "In config.toml:"] + changes.map { "• \($0)" }
    }

    /// Asks before `action`, once the version to install is there to say what it changes.
    private func ask(_ action: PluginAction, _ plugin: MarketplacePlugin) {
        guard action == .install || action == .update else {
            question = Question(plugin: plugin, action: action, download: nil)
            return
        }
        busy = plugin.name
        let (name, sha256) = (plugin.name, plugin.sha256)
        Task {
            switch await offMain({ try PluginDownload.fetch(name: name, sha256: sha256) }) {
            case let .success(download):
                problem = nil
                question = Question(plugin: plugin, action: action, download: download)
            case let .failure(error):
                // The page may show what the registry no longer lists.
                await load()
                problem = reason(error)
            }
            busy = nil
        }
    }

    private func load() async {
        loading = true
        defer { loading = false }
        switch await offMain({ try MarketplaceListing.fetch() }) {
        case let .success(fetched):
            listing = fetched
            problem = nil
        case let .failure(error):
            problem = reason(error)
        }
    }

    private func run(_ question: Question) {
        let (name, action, download) = (question.plugin.name, question.action, question.download)
        busy = name
        Task {
            let done = await offMain {
                switch action {
                case .install, .update: try download?.install()
                case .remove: try removePlugin(name: name)
                case .enable: try enablePlugin(name: name)
                }
            }
            await load()
            // After loading, which clears the problem of an earlier load.
            if case let .failure(error) = done { problem = reason(error) }
            busy = nil
            changed()
        }
    }

    private func offMain<Value: Sendable>(_ work: @escaping @Sendable () throws -> Value) async -> Result<Value, any Error> {
        await Task.detached { Result(catching: work) }.value
    }

    private func reason(_ error: any Error) -> String {
        if case let MarketplaceError.Failed(reason) = error { reason } else { "\(error)" }
    }
}
