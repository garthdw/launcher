# AGENTS.md

This file provides guidance to AI coding agents when working with code in this repository.

Launcher is a keyboard launcher (calculator, unit and currency conversion, window management) built to use as little memory as possible. The plugins are Rust and shared; each platform gets a native shell. macOS, the main target, is Swift/AppKit. Linux, for KDE Plasma first, is Qt on Wayland, and its shell uses the core directly in Rust.

## Commands

The toolchain is pinned in `rust-toolchain.toml`. The macOS shell targets macOS 26 and needs Xcode 26 or later. `scripts/bundle` also needs `cargo-about` (`cargo install --locked cargo-about --features cli`). The target is set in three places that must agree: `platforms` in `macos/Package.swift`, `LSMinimumSystemVersion` in `scripts/bundle` and `MACOSX_DEPLOYMENT_TARGET` in `.cargo/config.toml`.

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo test -p launcher-calc units            # single test, by name substring
just                                         # bundle, stop any running copy, run in the foreground
just run '100 N to lbf'                      # the same, opening the panel with this query
just build                                   # only build: the bundle on macOS, `target/release/launcher` on Linux, which a plain `cargo build` leaves out
scripts/bundle                               # macOS: Rust core, Swift bindings, signed target/release/Launcher.app
swift test --package-path macos              # the Swift shell's tests, after scripts/bundle
cargo test -p launcher-linux                 # the Linux shell's tests; needs Qt, so a plain `cargo test`, which needs only libdbus, leaves it out
target/release/launcher toggle               # Linux: open the running launcher's panel, or hide it
scripts/licenses target/release/licenses.json   # the licenses the About page shows, from cargo-about; scripts/bundle runs it
scripts/install                              # bundle, install as ~/Applications/Launcher.app, quit any running copy, link ~/.local/bin/launcher if absent, and open it; on Linux, install as ~/.local/bin/launcher
LAUNCHER_OPEN='100 N to lbf' target/release/Launcher.app/Contents/MacOS/Launcher   # open the panel at launch
target/release/Launcher.app/Contents/MacOS/Launcher config init   # write ~/.config/launcher/config.toml, every setting commented out
~/Applications/Launcher.app/Contents/MacOS/Launcher login status   # launch at login: on, off or status; only for a copy in an Applications folder, since even asking points macOS's login item at the copy that asks
pbpaste | target/release/Launcher.app/Contents/MacOS/Launcher secret set kagi.token   # store the Kagi API token in the keychain; `secret remove kagi.token` removes it
scripts/screenshots                          # bundle, then retake the README's screenshots in docs/screenshots
scripts/measure                              # bundle, then check memory and summon time against the budget over 6 launches
scripts/measure-linux                        # the same for the Linux shell, in a KWin session of its own; CI runs it
scripts/kwin-session COMMAND                 # Linux: run a command in a private KWin session, where scripts/press and scripts/shot work
footprint "$(pgrep -x Launcher)"             # memory, as Activity Monitor reports it
cargo build --profile profiling              # release with full symbols, for samply or xctrace
scripts/docs                                 # lint the docs with Vale, check links and diagrams, build the site
scripts/docs serve                           # preview the docs site at http://localhost:1313/launcher/
```

The Linux shell needs the development files of Qt 6.8 or later, KGuiAddons, KIO, KWindowSystem, LayerShellQt, libwayland and libdbus: on Arch, `qt6-base`, `kguiaddons`, `kio`, `kwindowsystem`, `layer-shell-qt`, `wayland` and `dbus`; on Ubuntu 26.04, those the `linux` job in `.github/workflows/ci.yml` installs. Only `--workspace` and `-p launcher-linux` build it. `just` and `just run` work there too.

`scripts/bundle` signs with the identity in `MAC_APP_SIGN`, or ad hoc without one, in which case macOS asks again for the Accessibility permission after every build, and may ask again for access to the keychain item holding the Kagi token. It writes the UniFFI bindings into `macos/Sources/launcher_ffiFFI` and `macos/Sources/LauncherFFI` (both ignored), so run it before `swift build --package-path macos`.

The app logs to stderr (`log(…)` in Swift, `launcher_core::log!` in Rust). When stderr is `/dev/null`, as it is when launched by Finder or `open`, `Log.swift` points it at `~/Library/Logs/launcher.log`; on Linux, `log_file.rs` points it at `~/.local/state/launcher/launcher.log` when stderr is `/dev/null` or the journal.

## Architecture

- `crates/launcher-core`: the `Plugin` trait, `Item` (with its `Icon`, `Action` and detail `Section`s), the fuzzy `Matcher` for names, `Plugins`, which orders results by `Item::relevance` (0–100, shared by every plugin), and `Hotkey`. No FFI or UI dependencies.
- `crates/launcher-config`: settings from `~/.config/launcher/config.toml` over the defaults, and the `config` command. Each plugin has a table, `[plugins.<name>]`, with `enabled` and its settings; an external plugin's are checked against the `[[setting]]` tables of its manifest. A mistake rejects the whole file with a message naming its line. `edit` changes one setting in the file's text, uncommenting or commenting out its line and keeping the rest, for the settings window. `migrate` brings a table up to date with the names and choices its settings had (`Setting::former`), when the marketplace updates a plugin.
- `crates/launcher-plugins`: `Launcher` builds the plugins the settings turn on, and `Commands`, the launcher's own, such as the Settings row that opens the settings window, which is always on, starts their background work and reloads the settings when the shell asks (⌘R; nothing watches the file). Shells hold a `Launcher` rather than choosing plugins. `settings_sections` describes every setting of the file, table by table, from `launcher-config`'s own and each plugin's `Plugin::settings`; `SettingsForm` adds external plugins' and the values the file gives, for the settings window. A test generates `default.toml` and `config.schema.json` from these descriptions, rewriting them and failing when they're out of date.
- `crates/launcher-apps`: app search over the macOS app folders (`bundles.rs`) or Linux's `.desktop` files (`desktop_entries.rs`), indexed on a background thread and rescanned on change and when the panel opens, with fuzzy matching, frecency and the app picked before for the same query.
- `crates/launcher-calc`: a calculator of our own for arithmetic, units, currency and dates relative to now: `expression.rs` reads and evaluates a query, `units.rs` holds the units and quantities, in f64. ECB exchange rates are cached on disk and refreshed in the background. Nothing outlives a query.
- `crates/launcher-cron`: says when a cron schedule runs, from a crontab or AWS, read in UTC.
- `crates/launcher-jwt`: decodes a pasted JSON Web Token (signature not verified).
- `crates/launcher-devtools`: one plugin of small developer conversions: base64, URL encoding, JSON, hashes, UUIDs and colours, which show a swatch (`Icon::Colour`). `encode <text>`, `decode <text>` and `hash <text>` show a row per encoding or hash; pasted text decodes only where it can't be anything else, such as base64 that can't be a word. Pasted JSON is reformatted as text, not parsed into values, so numbers keep their digits.
- `crates/launcher-dictionary`: definitions of words, for `define <word>` and as a fallback for a single word. A `Source` for each platform looks a word up on a background thread, and gives the detail's sections: `apple.rs` reads the markup the Dictionary app draws, through private functions of Dictionary Services found at run time, and shows the plain text the public one gives if they're missing or the markup isn't Oxford's, and `wiktionary.rs` reads the HTML of English Wiktionary, as reader.dict packs it, once the user has agreed to download it; it asks the server at most once a day for the archive's hash, to offer an update. `stardict.rs` reads the StarDict files it comes in, going through their lists on disk for each word and keeping nothing of them.
- `crates/launcher-kagi`: web search with Kagi for queries starting with its prefix, and as a fallback for the rest: a row that opens kagi.com in the browser, and with an API token, results from Kagi's Search API fetched on a background thread once typing pauses.
- `crates/launcher-marketplace`: installs external plugins from a curated registry, and the `plugin` command. The registry's `index.json` gives each plugin's archive and the hash of its files, which `plugins.lock` pins. An install is downloaded first, so the user confirms what it changes in `config.toml`; then it unpacks into a hidden folder beside the plugins, checks the hash, the manifest and that `config.toml` still loads, and renames it into place; it never runs the plugin's code. A receipt in the folder, `.launcher-installed`, tells it from the user's own plugins, which are never replaced. The running launcher does none of this: only the command and the settings window's Browse page do, in their own processes. When the empty panel opens and the last check is over three hours old, the launcher starts `plugin outdated` as a process of its own, which writes what it finds to the cache folder, beside the index and its `ETag`, so an unchanged index isn't downloaded again; the panel's badge comes from that file, less what was updated since. A check also records in `plugins.lock` the installed versions the registry revoked, and whether the user enabled one anyway; `Launcher` leaves a revoked plugin off as if its table said `enabled = false`, whatever `config.toml` says. `LAUNCHER_REGISTRY` points it at another index, such as one on `http://127.0.0.1` for testing.
- `crates/launcher-secret`: secrets such as API tokens in the platform's secret store (the login keychain through Security.framework on macOS, and the Secret Service on Linux, which KWallet and GNOME Keyring provide), read on demand, on a background thread since the user may have to unlock it, and the `secret` command. Each is a plugin's setting of the kind `Secret`, named `<plugin>.<key>`; an external plugin's are sent in its requests.
- `crates/launcher-system-settings`: finds the panes of the system's settings app and the settings in them, read once on a background thread. A `Source` reads them for each platform: `extensions.rs` from the search terms in each macOS pane's bundle, `plasma.rs` from what each page of Plasma's System Settings says of itself, in the CBOR Qt puts in a plugin's file.
- `crates/launcher-window`: window layouts and moves between displays as pure geometry, and their default hotkeys. Shells only read and move windows.
- `crates/launcher-ffi`: the UniFFI boundary the Swift shell calls, mirroring the core's types so the core stays free of FFI derives. Built as a static library linked into the app. `crates/uniffi-bindgen` is the matching bindgen CLI.
- `macos/`: the AppKit shell. A non-activating `NSPanel`, so the app the user was in stays frontmost for window management; global hotkeys through Carbon's `RegisterEventHotKey`; no Dock icon or main menu, so the panel handles ⌘Q, ⌘,, ⌘R and ⌘U itself; an optional menu bar item; launch at login through `SMAppService`. The settings window is an app nested in the bundle, `Contents/Helpers/Launcher Settings.app` (SwiftUI, the `LauncherSettings` target, sharing the `SettingsFile` target, and `IconImage`, which draws the core's icons, with the launcher), opened on ⌘, and gone when closed, so the launcher never loads SwiftUI; its About page shows the licenses `scripts/licenses` collects from the linked crates, accepting only those in `about.toml`; launch at login, which isn't in the file, it changes by running the launcher's own `login` command, since `SMAppService.mainApp` there would be the window; secrets it stores and removes with the launcher's `secret` command, since macOS asks before another app reads a keychain item; after writing a setting it posts the `dev.dewet.launcher.reload` distributed notification. Given arguments, the binary runs the `login`, `settings`, `config` and `secret` commands before starting AppKit. `Windows.swift` moves windows through the Accessibility API. `PanelLayout` holds arithmetic the shell can't leave to the core, such as how a row shares its width, free of AppKit so `swift test` covers it.

- `linux/`: the Linux shell, in Rust but for what draws. `view.cpp` is a small C++ layer over Qt Widgets, drawn on the CPU, behind the C interface in `view.h`; it takes its look from Plasma's style, palette, font and icons, and asks KWin to blur what's behind it. It launches apps with `KIO`, which Plasma's look loads anyway. `view.rs` is its Rust side, with a `View` trait that `panel.rs`, which decides what the panel does, is tested through. The panel is a Wayland layer-shell surface. `hotkeys.rs` registers global hotkeys with KDE's KGlobalAccel, or with the GlobalShortcuts portal on other desktops; `windows.rs` moves windows on Plasma: for each action it runs `windows.js` in KWin for a second, which asks the launcher over D-Bus where the active window goes; `bus.rs` holds the launcher's D-Bus name, which keeps to one copy and hears `launcher toggle` and requests to reload. Wayland can't type into another app without asking the user, so an action that pastes copies there. The settings window is the same binary run as `launcher settings`, a process that ends when it closes: `settings.rs` over `settings_view.cpp`, which share `toolkit.cpp` with the panel; after writing a setting it asks the launcher over D-Bus to reload.

Logic belongs in the shared Rust crates; shells stay thin: they draw results, register hotkeys, name the keys and run actions.

Plugins answer `query` synchronously on the UI thread for every keystroke, so they must stay well inside a frame; anything slow (network, disk) runs in the background ahead of time.

Settings and state live in `~/.config/launcher`, or in `LAUNCHER_CONFIG_DIR` when it's set, so a test or measurement can run without the user's settings (`launcher_core::config_directory`). Downloads that can be fetched again, such as exchange rates, live in the platform's cache folder (`launcher_core::cache_directory`). On Linux the XDG variables move them (`launcher_core::xdg_directory`).

## Memory

Memory is the main constraint: prefer work done on demand over state kept resident. Run `scripts/measure` before and after a change that adds a dependency or keeps state; it checks the bundled app against the budget at its top, with the panel open, hidden, and showing a detail long enough that Core Animation draws it on the GPU. `crates/launcher-plugins/tests/memory.rs` checks the plugins' live heap in CI. Raise either budget only deliberately, in the commit that needs it, and record what was measured in the PR.

`scripts/measure` needs a screen and its numbers depend on the Mac, so compare builds side by side in one session rather than against old figures. It leaves out LaunchServices' `CoreServices` region, which swings by several MB in every app with the system's state. `scripts/measure-linux` needs no screen, and its budget is lower.

## Rust coding guidelines

- Prioritize code correctness and clarity. Speed and efficiency are secondary priorities unless otherwise specified.
- Comments only explain why code is written as it is, where that's not obvious; don't summarize the code.
- Prefer implementing functionality in existing files unless it is a new logical component. Avoid creating many small files.
- Avoid functions that panic like `unwrap()`, and indexing that may go out of bounds; propagate errors with `?`.
- Log with `launcher_core::log!`, not `eprintln!`: the installed app's stderr is a file, and `eprintln!` panics when a write to it fails. Clippy enforces it; only the `config` command, writing to its terminal, is exempt.
- Never silently discard errors with `let _ =` on fallible operations: propagate them, log them, or handle them explicitly.
- Never create files with `mod.rs` paths - prefer `src/some_module.rs` instead of `src/some_module/mod.rs`.
- When creating new crates, set the library root in `Cargo.toml` with `[lib] path = "...rs"` instead of the default `lib.rs`, for descriptive naming.
- Avoid creative additions unless explicitly requested.
- Use full words for variable names (no abbreviations like "q" for "queue").

## Verifying changes

A change is done when it works in the real app, not just when tests pass. Run it with `just run '<query>'`, check the `summon to focus` line it logs, then drive the panel with `scripts/press` (real key presses, including ⌥Space) and check the screen (`scripts/shot panel.png` saves the open panel) and clipboard. A PR with a visible change includes screenshots: see the `pr` skill (`.agents/skills/pr/SKILL.md`). The `drive-app` skill (`.agents/skills/drive-app/SKILL.md`) walks through it and the traps that look like app bugs. `scripts/press` needs the Accessibility permission for the terminal. On Linux, do this in `scripts/kwin-session`, which leaves the user's own session alone.

## Docs

`docs/` holds the user and contributor docs, which `docs-site/` (Hugo, Hextra theme) publishes to GitHub Pages from `main`. When a change makes a page wrong or incomplete, update the page in the same change. `docs/contributing/writing-docs.md` has the page types and style; `scripts/docs` must pass with no warnings.

## Project workflow

- Decisions and follow-ups are recorded on GitHub issues, not in agent memory. Before starting work on an issue, read its comments: decisions recorded there are settled.
- How-tos and conventions belong in this file, `docs/` or a skill, never only in an agent's memory.
- Never rewrite pushed history: no force push, no amending a pushed commit. Restack by merging the base in.
- Every issue gets one type label (`feature`, `bug`, `perf`, `chore`, `docs`, `exploration`, `tracker`); `needs-decision` and `parked` mark status. `core` or `plugins` says where the work lands: `core` when it needs the core, a shell or the plugin protocol to change, `plugins` when a plugin can provide it on the existing API. A plugin that needs a core change gets its own `core` issue, which the plugin's issue depends on.
- A milestone is a deliverable: something that ships, with a description that says when it's done. It closes when it ships, and its "decisions and order" tracker issue drives it (the `milestone` skill). Ongoing concerns, such as performance, are labels, not milestones.
- Add dependencies with `cargo add` at their latest version, to `[workspace.dependencies]`, used from crates with `.workspace = true`.
- How-tos live as skills in `.agents/skills` (`.claude/skills` links to it): `pr`, `drive-app`, `milestone`, `bump-deps`, `release`. Read the one that fits before starting.
