import AppKit
import Carbon.HIToolbox
import IconImage
import LauncherFFI
import SettingsFile
import SwiftUI

/// The form, read afresh after each write, so the values and the problem are the file's.
@MainActor @Observable
final class SettingsModel {
    var form = settingsForm()
    /// Why a field's last value wasn't written, by its table and key.
    var refused: [[String]: String] = [:]
    /// Why config.toml couldn't be opened in an editor.
    var unopened: String?

    func set(_ text: String, table: [String], key: String) {
        do {
            form = try setSetting(table: table, key: key, text: text)
            refused[table + [key]] = nil
            post(reloadSettingsNotification)
        } catch {
            refused[table + [key]] = reason(error)
        }
    }

    func pluginsChanged() {
        form = settingsForm()
        post(reloadSettingsNotification)
    }
}

/// What the sidebar selects.
private enum Page: Hashable {
    /// A table of the config file, by where it is there.
    case table([String])
    /// The marketplace.
    case browse
    /// Launcher's version and licenses.
    case about
}

struct SettingsView: View {
    @State private var model = SettingsModel()
    @State private var selected: Page? = CommandLine.arguments.contains(browsePluginsArgument) ? .browse : .table([])
    /// How often the launcher asked for the marketplace, which loads it again each time.
    @State private var visits = 0

    var body: some View {
        NavigationSplitView {
            List(selection: $selected) {
                rows(.launcher)
                Section("Built-in") { rows(.builtIn) }
                Section("Plugins") {
                    Label("Browse", systemImage: "puzzlepiece.extension").tag(Page.browse)
                    rows(.external)
                }
                Section {
                    Label("About", systemImage: "info.circle").tag(Page.about)
                }
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200)
        } detail: {
            Form {
                if let problem = model.form.problem {
                    ProblemLabel(text: problem)
                }
                if let unopened = model.unopened {
                    Label(unopened, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
                }
                if selected == .browse {
                    MarketplaceView(visits: visits, changed: model.pluginsChanged)
                }
                if selected == .about {
                    AboutView()
                }
                if let section = model.form.sections.first(where: { .table($0.table) == selected }) {
                    Section {
                        ForEach(section.fields, id: \.key) { field in
                            FieldView(field: field, table: section.table, model: model)
                        }
                        if section.table.isEmpty { LoginItemField() }
                    } header: {
                        Text(section.title)
                    } footer: {
                        if !section.description.isEmpty {
                            Description(text: section.description).foregroundStyle(.secondary)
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
        .onReceive(DistributedNotificationCenter.default().publisher(for: browsePluginsNotification)) { _ in
            selected = .browse
            visits += 1
        }
    }

    private func rows(_ group: SettingsGroup) -> some View {
        ForEach(model.form.sections.filter { $0.group == group }, id: \.table) { section in
            Label { Text(section.title) } icon: { Image(nsImage: section.icon.image(side: 20)) }
                .tag(Page.table(section.table))
        }
    }

    private func openFile() {
        do throws(SettingsFileProblem) {
            let (file, editor) = try settingsFileEditor()
            model.unopened = nil
            NSWorkspace.shared.open([file], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
        } catch {
            model.unopened = error.reason
        }
    }
}

/// The app icon's sky blue, deeper in light mode to keep its contrast on white.
let codeColour = Color(nsColor: NSColor(name: nil) { appearance in
    appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        ? NSColor(srgbRed: 0x5A / 255, green: 0xB4 / 255, blue: 0xE6 / 255, alpha: 1)
        : NSColor(srgbRed: 0x2A / 255, green: 0x7A / 255, blue: 0xB8 / 255, alpha: 1)
})

/// `text` with its inline Markdown, such as `code` and *emphasis*, drawn.
func markdown(_ text: String) -> Text {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    var attributed = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    // Code is something to type, so it stands out from the secondary text around it.
    for run in attributed.runs where run.inlinePresentationIntent?.contains(.code) == true {
        attributed[run.range].foregroundColor = codeColour
        attributed[run.range].backgroundColor = .primary.opacity(0.08)
    }
    return Text(attributed)
}

/// A description's lines in inline Markdown, those starting "- " as list items whose wrapped
/// lines indent under their text, which a single `Text` can't do.
struct Description: View {
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(text.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                if line.hasPrefix("- ") {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text("•")
                        markdown(String(line.dropFirst(2)))
                    }
                } else {
                    markdown(String(line))
                }
            }
        }
    }
}

/// Why something doesn't work, in inline Markdown the user can copy.
struct ProblemLabel: View {
    let text: String

    var body: some View {
        Label { markdown(text) } icon: { Image(systemName: "exclamationmark.triangle") }
            .foregroundStyle(.red)
            .textSelection(.enabled)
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
                Description(text: field.description).font(.caption).foregroundStyle(.secondary)
            }
            if let refused = model.refused[table + [field.key]] {
                markdown(refused).font(.caption).foregroundStyle(.red)
            }
        }
    }

    @ViewBuilder private var control: some View {
        switch field.kind {
        case .bool:
            Toggle(field.title, isOn: Binding(get: { field.value == "true" }, set: { set(String($0)) }))
        case let .choice(choices):
            // A closure, not `set: set`: Swift 6.3 crashes turning a method into `Binding`'s
            // `@isolated(any)` setter.
            Picker(field.title, selection: Binding(get: { field.value }, set: { set($0) })) {
                ForEach(choices, id: \.self) { Text($0).tag($0) }
            }
        case .list:
            CommitField(title: field.title, text: field.value, prompt: "Comma-separated", commit: set)
        case let .hotkey(optional):
            HotkeyField(title: field.title, text: field.value, optional: optional, commit: set)
        case .text, .integer:
            CommitField(title: field.title, text: field.value, commit: set)
        case let .secret(name):
            SecretField(title: field.title, name: name)
                // Else another plugin's field in the same place would keep what was typed here.
                .id(name)
        }
    }

    private func set(_ text: String) {
        model.set(text, table: table, key: field.key)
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
            // A grouped form draws fields borderless, so they read as labels.
            .textFieldStyle(.roundedBorder)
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

/// A hotkey, recorded from the next key pressed after a click; Esc cancels. The core says why a
/// hotkey it won't take, such as one without ctrl, alt or cmd, was refused.
struct HotkeyField: View {
    let title: String
    let text: String
    let optional: Bool
    let commit: (String) -> Void
    @State private var monitor: Any?

    var body: some View {
        LabeledContent(title) {
            HStack {
                if optional, text != "none", monitor == nil {
                    Button("Clear", systemImage: "xmark.circle.fill") { commit("none") }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Turn this hotkey off")
                }
                Button(action: { monitor == nil ? record() : stop() }) {
                    Text(monitor == nil ? (text == "none" ? "None" : text) : "Press a hotkey…")
                        .foregroundStyle(monitor == nil ? .primary : Color.accentColor)
                        .frame(minWidth: 140)
                }
            }
        }
        .onDisappear(perform: stop)
    }

    private func record() {
        post(pauseHotkeysNotification)
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            let modifiers = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
                .intersection([.control, .option, .command, .shift])
            if Int(event.keyCode) == kVK_Escape, modifiers.isEmpty {
                stop()
            } else if let key = Key(keyCode: Int(event.keyCode)) {
                stop()
                let hotkey = Hotkey(
                    key: key,
                    control: modifiers.contains(.control),
                    option: modifiers.contains(.option),
                    command: modifiers.contains(.command),
                    shift: modifiers.contains(.shift)
                )
                if let text = hotkeyText(hotkey: hotkey) { commit(text) }
            } else {
                NSSound.beep()
            }
            return nil
        }
    }

    private func stop() {
        guard let monitor else { return }
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
        post(resumeHotkeysNotification)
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
        // AppKit focuses the first text field, where a stray keystroke would replace the hotkey.
        DispatchQueue.main.async { window.makeFirstResponder(nil) }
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
