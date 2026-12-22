// swift-tools-version: 6.2
import PackageDescription

// `scripts/bundle` builds the Rust static library and writes the UniFFI bindings this links:
// `Sources/launcher_ffiFFI` (C header and module map) and `Sources/LauncherFFI`.
let package = Package(
    name: "Launcher",
    platforms: [.macOS(.v26)],
    targets: [
        .systemLibrary(name: "launcher_ffiFFI", path: "Sources/launcher_ffiFFI"),
        // The Rust core, linked into each executable that imports it.
        .target(
            name: "LauncherFFI",
            dependencies: ["launcher_ffiFFI"],
            linkerSettings: [
                .unsafeFlags(["-L", Context.packageDirectory + "/../target/release"]),
                .linkedLibrary("launcher_ffi"),
            ]
        ),
        // What the launcher and the settings window share: the config file and the keys of hotkeys.
        .target(name: "SettingsFile", dependencies: ["LauncherFFI"]),
        // Draws the core's icons, for the launcher's rows and the settings window's sidebar.
        .target(name: "IconImage", dependencies: ["LauncherFFI"]),
        .target(name: "PanelLayout"),
        .testTarget(name: "PanelLayoutTests", dependencies: ["PanelLayout"]),
        .executableTarget(name: "Launcher", dependencies: ["IconImage", "LauncherFFI", "PanelLayout", "SettingsFile"]),
        // The settings window, in a process of its own so the launcher never loads SwiftUI.
        .executableTarget(name: "LauncherSettings", dependencies: ["IconImage", "LauncherFFI", "SettingsFile"]),
    ]
)
