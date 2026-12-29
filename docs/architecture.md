---
title: Architecture
description: How Launcher splits into shared Rust plugins and a thin native shell, and why it's built to use little memory.
page_type: concept
weight: 100
---

# Architecture

Launcher is a set of Rust crates that every platform shares, with a thin native shell for each platform. The Rust crates hold the plugins and every decision about what to show. The shell draws the results, registers the hotkeys and runs the actions. The macOS shell is Swift and AppKit. The Linux shell is Rust with a small C++ layer over Qt, and calls the Rust crates directly.

```mermaid
flowchart TB
  subgraph shell["macOS shell (Swift, AppKit)"]
    panel["Panel and hotkeys"]
    windows["Windows.swift: moves windows"]
  end
  linux["Linux shell (Rust, Qt)"]
  ffi["launcher-ffi: UniFFI boundary"]
  subgraph rust["Shared Rust crates"]
    plugins["launcher-plugins: Launcher"]
    config["launcher-config: settings"]
    each["One crate per plugin: calc, apps, system-settings, cron, jwt, devtools, dictionary, kagi"]
    core["launcher-core: Plugin, Item, Matcher"]
    window["launcher-window: layouts"]
  end
  panel --> ffi
  windows --> ffi
  linux --> plugins
  ffi --> plugins
  ffi --> window
  plugins --> config
  plugins --> each
  each --> core
```

## The crates

| Crate | Holds |
|-------|-------|
| `launcher-core` | The `Plugin` trait, `Item` with its icon, action and detail sections, the fuzzy `Matcher`, and `Plugins`, which orders the results. No UI or FFI code. |
| `launcher-config` | The settings file over the defaults, and the `config` command. |
| `launcher-plugins` | `Launcher`, which starts the plugins the settings turn on and reloads them. A shell holds a `Launcher` instead of choosing plugins. |
| `launcher-calc` | The calculator: `expression.rs` reads and evaluates a query, `units.rs` holds the units, `rates.rs` the exchange rates. |
| `launcher-apps` | App search, indexed on a background thread and rescanned on change. |
| `launcher-system-settings` | The panes of System Settings and the settings in them. |
| `launcher-cron`, `launcher-jwt`, `launcher-kagi` | Cron schedules, JSON Web Tokens and Kagi search. |
| `launcher-devtools` | Developer tools: base64, URL encoding, JSON, hashes, UUIDs and colours. |
| `launcher-dictionary` | Definitions, from macOS's own dictionaries or, on Linux, a downloaded copy of Wiktionary. |
| `launcher-ext` | External plugins under `~/.config/launcher/plugins/`: manifest parsing, login-shell `PATH` resolution and JSON Lines process host. |
| `launcher-marketplace` | Installs external plugins from the marketplace, checked against the hash of the version reviewed, and the `plugin` command. |
| `launcher-secret` | Secrets in the platform's secret store, and the `secret` command. |
| `launcher-window` | Window layouts and display moves as geometry, and their default hotkeys. |
| `launcher-ffi` | The UniFFI boundary that the Swift shell calls. It mirrors the core's types, so the core needs no FFI code. |

## A query

Every keystroke runs every plugin's `query` on the UI thread. `Plugins` drops empty answers and orders the groups by their best item's relevance, from 0 to 100, which every plugin scores on the same scale. A plugin's own order stands within its group.

`query` has to finish well inside a frame, so it never touches the network or the disk. Anything slow runs ahead of time on a background thread: the app index, the System Settings panes, the exchange rates, Kagi's results. When that work changes what a query would show, the plugin calls back, and the shell asks again.

A plugin builds a detail only when you open it. A cron schedule's next runs or a token's times cost nothing until then.

When a plugin panics, `Plugins` turns it off and shows a notice in its place, and the rest of Launcher keeps working. ⌘R starts it again.

## Memory

Memory is the main constraint. Launcher sits in the background all day, so every megabyte it holds is a megabyte another app can't use.

- Launcher works things out on demand instead of keeping them: details wait until they open, and the calculator keeps nothing between queries. Kagi keeps only its last search, and the dictionary only its last word.
- The panel is a plain `NSPanel` drawn by AppKit, with no web view.
- The menu bar item costs about 2 MB, so it's off by default.

`scripts/measure` checks the app's memory and how fast the panel opens against a budget, and `crates/launcher-plugins/tests/memory.rs` checks the plugins' heap in CI. See [Measure memory](contributing/memory.md).

## The macOS shell

The macOS shell is one `NSPanel` that doesn't activate the app. The app you were in stays frontmost while the panel is open, so the window hotkeys act on its window.

- Hotkeys go through Carbon's `RegisterEventHotKey`, which works without the Accessibility permission.
- `Windows.swift` reads and moves windows through the Accessibility API. Where a window should go is `launcher-window`'s decision.
- Launcher has no Dock icon and no main menu, so the panel handles its shortcuts, such as ⌘Q and ⌘R, itself.
- The settings window is a second app inside the bundle, `Contents/Helpers/Launcher Settings.app`, written in SwiftUI. It runs only while the window is open, so the launcher never loads SwiftUI. It reads and writes the settings through its own copy of the Rust library, then posts a distributed notification that makes the launcher reload them. Unlike ⌘R, that reload restarts an external plugin only when its manifest or table changed. Its Browse page also installs and removes the marketplace's plugins. Its About page shows the licenses of the linked crates, which `scripts/licenses` collects for `scripts/bundle`.
- The launcher looks for plugin updates every three hours by running its own `plugin outdated` command as a separate process, so fetching the marketplace's index leaves nothing in its memory. The command writes what it finds to the cache folder, and the panel reads that. It records revoked plugins in `plugins.lock`, which the launcher reads to keep them off without the network. It keeps the index there too, with its `ETag`, so the server sends the index again only when it has changed.
- `PanelLayout` holds the arithmetic the shell can't leave to Rust, such as how a row shares its width. It has no AppKit code, so `swift test` covers it.

## The Linux shell

The Linux shell is one window that Qt Widgets draws on the CPU, so it loads no graphics driver. It runs on Wayland only, and on KDE Plasma first. The settings window is the same program run as `launcher settings`, in a process that ends when the window closes.

- The panel is a layer-shell surface, which Wayland places above other windows. It takes its style, colours, font and icons from Plasma, and KWin blurs what's behind it.
- Hotkeys go through KGlobalAccel on KDE. Other desktops get them through the GlobalShortcuts portal, where the desktop may ask you first and its settings decide the keys.
- Only KWin can move another app's window. For each window hotkey, Launcher runs a small script in KWin. The script tells Launcher about the window and the displays, then puts the window where `launcher-window` says. KWin drops the script a second later.
- Launcher holds a name on the session's D-Bus. A second copy finds the name taken, opens the first copy's panel and exits. The `launcher toggle` command uses the same name.
- Only `view.cpp` knows Qt. The Rust code calls it through a C interface, so tests cover what the panel does without a screen.

Both shells stay thin: logic that both need belongs in a Rust crate.
