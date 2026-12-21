import AppKit
import LauncherFFI
import SwiftUI

/// Posted after a setting is written; the launcher reloads its settings, as ⌘R does.
let reloadNotification = Notification.Name("dev.dewet.launcher.reload")

/// The form, read afresh after each write, so the values and the problem are the file's.
@MainActor @Observable
final class SettingsModel {
    var form = settingsForm()
    /// Why a field's last value wasn't written, by `id(table:key:)`.
    var refused: [String: String] = [:]
    /// Why config.toml couldn't be opened in an editor.
    var unopened: String?

    static func id(table: [String], key: String) -> String {
        (table + [key]).joined(separator: ".")
    }

    func set(_ value: SettingValue, table: [String], key: String) {
        let id = Self.id(table: table, key: key)
        do {
            try setSetting(table: table, key: key, value: value)
            refused[id] = nil
            DistributedNotificationCenter.default().postNotificationName(
                reloadNotification, object: nil, userInfo: nil, deliverImmediately: true
            )
        } catch let SettingError.Refused(reason) {
            refused[id] = reason
        } catch {
            refused[id] = "\(error)"
        }
        form = settingsForm()
    }
}

struct SettingsView: View {
    @State private var model = SettingsModel()
    @State private var selected: [String]? = []

    var body: some View {
        NavigationSplitView {
            List(selection: $selected) {
                ForEach(model.form.sections.filter { !isPlugin($0) }.prefix(1), id: \.table) { sidebarRow($0) }
                Section("Plugins") {
                    ForEach(model.form.sections.filter(isPlugin), id: \.table) { sidebarRow($0) }
                }
                ForEach(model.form.sections.filter { !isPlugin($0) }.dropFirst(), id: \.table) { sidebarRow($0) }
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200)
        } detail: {
            Form {
                if let problem = model.form.problem {
                    Label(LocalizedStringKey(problem), systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                }
                if let unopened = model.unopened {
                    Label(unopened, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
                }
                if let section = model.form.sections.first(where: { $0.table == selected }) {
                    Section {
                        ForEach(section.fields, id: \.key) { field in
                            FieldView(field: field, table: section.table, model: model)
                        }
                    } header: {
                        Text(section.title)
                    } footer: {
                        if !section.description.isEmpty {
                            Text(LocalizedStringKey(section.description)).foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .toolbar {
                Button("Open config.toml", systemImage: "doc.text", action: openFile)
            }
        }
        .frame(minWidth: 640, minHeight: 440)
    }

    private func isPlugin(_ section: SettingsSection) -> Bool {
        section.table.first == "plugins"
    }

    private func sidebarRow(_ section: SettingsSection) -> some View {
        Text(section.title).tag(Optional(section.table))
    }

    private func openFile() {
        do {
            let file = URL(fileURLWithPath: try settingsFile())
            let workspace = NSWorkspace.shared
            guard let editor = workspace.urlForApplication(toOpen: file)
                ?? workspace.urlForApplication(withBundleIdentifier: "com.apple.TextEdit")
            else {
                model.unopened = "No app opens \(file.path)."
                return
            }
            model.unopened = nil
            workspace.open([file], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
        } catch let SettingsFileError.Unavailable(reason) {
            model.unopened = reason
        } catch {
            model.unopened = "\(error)"
        }
    }
}

/// A setting's control, its description and why its last value wasn't written.
struct FieldView: View {
    let field: SettingField
    let table: [String]
    let model: SettingsModel

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            control
            if !field.description.isEmpty {
                Text(LocalizedStringKey(field.description)).font(.caption).foregroundStyle(.secondary)
            }
            if let refused = model.refused[SettingsModel.id(table: table, key: field.key)] {
                Text(LocalizedStringKey(refused)).font(.caption).foregroundStyle(.red)
            }
        }
    }

    @ViewBuilder private var control: some View {
        switch field.kind {
        case .bool:
            Toggle(field.title, isOn: Binding(
                get: { if case let .bool(value) = field.value { value } else { false } },
                set: { set(.bool(value: $0)) }
            ))
        case let .choice(choices):
            Picker(field.title, selection: Binding(
                get: { text(field.value) },
                set: { set(.text(value: $0)) }
            )) {
                ForEach(choices, id: \.self) { Text($0).tag($0) }
            }
        case .integer:
            CommitField(title: field.title, text: text(field.value)) { typed in
                guard let number = Int64(typed.trimmingCharacters(in: .whitespaces)) else {
                    model.refused[SettingsModel.id(table: table, key: field.key)] = "`\(typed)` isn't a whole number"
                    return
                }
                set(.integer(value: number))
            }
        case .list:
            CommitField(title: field.title, text: text(field.value), prompt: "Comma-separated") { typed in
                let values = typed.split(separator: ",")
                    .map { $0.trimmingCharacters(in: .whitespaces) }
                    .filter { !$0.isEmpty }
                set(.list(values: values))
            }
        case .text, .hotkey:
            CommitField(title: field.title, text: text(field.value)) { set(.text(value: $0)) }
        }
    }

    private func set(_ value: SettingValue) {
        model.set(value, table: table, key: field.key)
    }

    private func text(_ value: SettingValue) -> String {
        switch value {
        case let .bool(value): String(value)
        case let .text(value): value
        case let .integer(value): String(value)
        case let .list(values): values.joined(separator: ", ")
        }
    }
}

/// A text field that writes its value once, on ↵ or when it loses focus, rather than at every
/// keystroke, which would write half-typed values.
struct CommitField: View {
    let title: String
    let text: String
    var prompt = ""
    let commit: (String) -> Void
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField(title, text: $draft, prompt: Text(prompt))
            .focused($focused)
            .onAppear { draft = text }
            .onChange(of: text) { draft = text }
            .onSubmit(write)
            .onChange(of: focused) { if !focused { write() } }
    }

    private func write() {
        if draft != text { commit(draft) }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    func applicationDidFinishLaunching(_: Notification) {
        NSApp.mainMenu = mainMenu()
        let window = NSWindow(contentViewController: NSHostingController(rootView: SettingsView()))
        window.title = "Launcher Settings"
        window.setContentSize(NSSize(width: 760, height: 520))
        window.center()
        window.makeKeyAndOrderFront(nil)
        self.window = window
        NSApp.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool {
        true
    }

    private func mainMenu() -> NSMenu {
        let menu = NSMenu()
        let app = NSMenu()
        app.addItem(withTitle: "Quit Launcher Settings", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: "Edit")
        for (title, action, key) in [
            ("Undo", Selector(("undo:")), "z"),
            ("Redo", Selector(("redo:")), "Z"),
            ("Cut", #selector(NSText.cut(_:)), "x"),
            ("Copy", #selector(NSText.copy(_:)), "c"),
            ("Paste", #selector(NSText.paste(_:)), "v"),
            ("Select All", #selector(NSText.selectAll(_:)), "a"),
        ] {
            edit.addItem(withTitle: title, action: action, keyEquivalent: key)
        }
        let window = NSMenu(title: "Window")
        window.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        for submenu in [app, edit, window] {
            menu.addItem(withTitle: submenu.title, action: nil, keyEquivalent: "").submenu = submenu
        }
        return menu
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = AppDelegate()
    app.delegate = delegate
    app.run()
}
