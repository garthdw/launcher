import AppKit
import SwiftUI

/// The licenses `scripts/licenses` writes into this app's resources.
private struct Licenses: Decodable {
    struct License: Decodable {
        let name: String
        let text: String
    }

    /// Something linked into Launcher.
    struct Component: Decodable {
        let name: String
        let version: String
        let source: URL
        let licenses: [String]
        let texts: [String]
    }

    let own: [License]
    let components: [Component]

    static func load() throws -> Licenses {
        let file = Bundle.main.bundleURL.appending(path: "Contents/Resources/licenses.json")
        return try JSONDecoder().decode(Licenses.self, from: Data(contentsOf: file))
    }
}

/// Launcher's version, where to find out more, and the licenses of it and what it's built with.
struct AboutView: View {
    @State private var licenses: Licenses?
    @State private var problem: String?

    var body: some View {
        Section {
            HStack(spacing: 12) {
                Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 64, height: 64)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Launcher").font(.title2.bold())
                    Text("Version \(version)").foregroundStyle(.secondary).textSelection(.enabled)
                    HStack(spacing: 12) {
                        Link("Documentation", destination: URL(string: "https://docs.dewet.dev/launcher/")!)
                        Link("Source", destination: URL(string: "https://github.com/garthdw/launcher")!)
                        Link("Releases", destination: URL(string: "https://github.com/garthdw/launcher/releases")!)
                    }
                    .font(.caption)
                }
            }
        }
        .onAppear(perform: load)
        if let problem {
            ProblemLabel(text: problem)
        }
        if let licenses {
            Group {
                Section {
                    ForEach(licenses.own, id: \.name) { license in
                        DisclosureGroup(license.name) { LicenseText(text: license.text) }
                    }
                } header: {
                    Text("License")
                } footer: {
                    Text("Launcher is licensed under either of these, at your option.").foregroundStyle(.secondary)
                }
                Section("Third-party software") {
                    ForEach(licenses.components, id: \.source) { component in
                        DisclosureGroup {
                            Link("Source", destination: component.source)
                                .font(.caption)
                                .accessibilityLabel("Source of \(component.name)")
                            ForEach(component.texts, id: \.self) { LicenseText(text: $0) }
                        } label: {
                            LabeledContent("\(component.name) \(component.version)", value: component.licenses.joined(separator: ", "))
                        }
                    }
                }
            }
            .disclosureGroupStyle(RowDisclosureStyle())
        }
    }

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unknown"
    }

    private func load() {
        do {
            licenses = try Licenses.load()
        } catch {
            problem = "Can't read the licenses: \(error.localizedDescription)"
        }
    }
}

/// Opens on a click anywhere in the row; the standard style opens only on its small arrow.
private struct RowDisclosureStyle: DisclosureGroupStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Button { configuration.isExpanded.toggle() } label: {
                HStack {
                    Image(systemName: "chevron.right")
                        .font(.caption.bold())
                        .rotationEffect(.degrees(configuration.isExpanded ? 90 : 0))
                        .accessibilityHidden(true)
                    configuration.label.frame(maxWidth: .infinity, alignment: .leading)
                }
                // Reaches into the form's padding around the row, without making the row taller.
                .padding(.vertical, 8)
                .contentShape(Rectangle())
                .padding(.vertical, -8)
            }
            .buttonStyle(.plain)
            .accessibilityValue(configuration.isExpanded ? "Expanded" : "Collapsed")
            if configuration.isExpanded {
                configuration.content
            }
        }
    }
}

private struct LicenseText: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}
