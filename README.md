# Launcher

A fast, native keyboard launcher for macOS and Linux that stays light on memory. It finds apps and System
Settings panes, calculates, converts units and currencies, and moves windows. The built-in plugins
are Rust, the macOS shell is AppKit and the Linux shell is Qt; you can add your own
[external plugins](docs/external-plugins/_index.md) in any language. See the
[docs](https://docs.dewet.dev/launcher/).

⌥Space opens the panel. → on a result opens its details; click a picture for the full size. ⌘K
lists what else a result can do, such as showing an app in Finder, copying its path, or copying a
calculation without its unit or to full precision.

| Feature | |
|---|---|
| Apps and System Settings panes, fuzzy matched | <a href="docs/screenshots/search.png"><img src="docs/screenshots/search.png" width="320" alt="Searching bluetooth lists System Settings panes and an app"></a> |
| Unit conversion | <a href="docs/screenshots/units.png"><img src="docs/screenshots/units.png" width="320" alt="100 N to lbf gives 22.4809 lbf"></a> |
| Currency conversion with ECB rates | <a href="docs/screenshots/currency.png"><img src="docs/screenshots/currency.png" width="320" alt="250 usd in eur gives the amount in euros and the age of the ECB rates"></a> |
| Dates relative to now | <a href="docs/screenshots/date.png"><img src="docs/screenshots/date.png" width="320" alt="now + 90 days gives a date in March"></a> |
| Cron schedules, with their next runs | <a href="docs/screenshots/cron.png"><img src="docs/screenshots/cron.png" width="320" alt="A cron schedule's description and next runs in UTC and local time"></a> |
| JSON Web Tokens, decoded | <a href="docs/screenshots/jwt.png"><img src="docs/screenshots/jwt.png" width="320" alt="A decoded token's header, payload and times"></a> |
| Developer tools: base64 and URL encoding, JSON, hashes, UUIDs and colours | <a href="docs/screenshots/colour.png"><img src="docs/screenshots/colour.png" width="320" alt="#ff8800 shows as rgb() and hsl() with orange swatches"></a> |
| Window layouts, by hotkey | ⌃⌥ with an arrow for halves, U I J K for quarters, D F G for thirds, ↵ to maximise; ⌃⌥⌘ ← or → for another display |

## Build

You need the Rust toolchain pinned in `rust-toolchain.toml` (rustup installs it), Xcode 26 or
later, and [cargo-about](https://github.com/EmbarkStudios/cargo-about), which collects the
dependencies' licenses for the settings window's About page:

```sh
cargo install --locked cargo-about --features cli
```

```sh
just              # builds and runs the app, logging to the terminal
scripts/bundle    # or just builds target/release/Launcher.app
open target/release/Launcher.app
```

## Install

```sh
brew install garthdw/tap/launcher
```

Or download the zip from the [latest release](https://github.com/garthdw/launcher/releases/latest),
unzip it and move `Launcher.app` to `/Applications`. The app is not notarised, so on first launch
choose **Open Anyway** in System Settings → Privacy & Security. To build and install from source
instead:

```sh
scripts/install   # or `just install`
```

This builds the app, installs it as `~/Applications/Launcher.app`, quits any running copy (only
one can hold ⌥Space), links `~/.local/bin/launcher` to it and starts it. Started from Finder, `open` or at login, the app
logs to `~/Library/Logs/launcher.log`, rotating it to `launcher.log.1` at launch once it passes
1 MB; started from a terminal, it logs there instead.

On Linux, `scripts/install` builds the Qt shell and installs it as `~/.local/bin/launcher`. It runs
on Wayland, and on KDE Plasma first; see
[Install on Linux](docs/installation.md#install-on-linux) for the packages it needs. Meta+Space
opens the panel, and `launcher login on` opens it at login.

### Signing

macOS ties the Accessibility permission, which moving windows needs, to the app's code signature.
Without a signing identity the app is signed ad hoc, which gives every build a new identity, so
macOS asks for the permission again after each build and install. To keep it, sign with a
certificate, such as the free Apple Development one Xcode creates when you sign in under Settings
› Accounts. List your identities:

```sh
security find-identity -v -p codesigning
```

and set `MAC_APP_SIGN` to one, by its name or hash, in your shell's profile:

```sh
export MAC_APP_SIGN='Apple Development: Jane Doe (ABCDE12345)'
```

## Settings

Settings live in `~/.config/launcher/config.toml`: the launcher's hotkey, whether its menu bar
item shows, each window action's hotkey (or `"none"`), and which plugins are on. ⌘, in the
launcher opens a settings window that edits them. ⌥⌘, opens the file itself, first writing one
with every setting commented out at its default, with comments explaining them; uncomment only what you change, so later defaults still reach the rest.
`LAUNCHER_CONFIG_DIR` moves the folder, with the app's other state, elsewhere. `config init`
writes the same file from a terminal:

```sh
target/release/Launcher.app/Contents/MacOS/Launcher config init
```

The menu bar item, off by default since it takes about 2 MB (`menu_bar = true` shows it), opens
the launcher, the settings window or the settings file, reloads the settings, quits, and turns Launch at Login on or
off. Launch at Login isn't in the file, since macOS keeps it: System Settings › General › Login
Items changes it too, and it stays as set when the item is hidden. Without the item, set it in the
settings window or from a terminal. Only a copy in an Applications folder can open at
login (see Install), not a `target/release` build:

```sh
~/Applications/Launcher.app/Contents/MacOS/Launcher login on   # or off, or status
```

⌘Q in the launcher quits, with or without the item.

Hotkeys are modifiers and a key joined by `+`, such as `"ctrl+alt+left"` or `"cmd+shift+k"`. The
launcher reads the file again when you press ⌘R in it, or choose Reload Settings from the menu
bar item. If the file has a mistake, the launcher keeps the
settings it had and says what's wrong; if another app holds a hotkey exclusively, it says which
setting it can't use. Apps that registered a hotkey without exclusivity lose it to the launcher
while it runs, and clashes with macOS's own shortcuts (such as Spotlight's ⌘Space) can't be
detected. Editors that read `#:schema` lines
(Taplo, the Even Better TOML extension) check and complete the file against
[`config.schema.json`](crates/launcher-config/config.schema.json).

## Kagi web search

A query that starts with `k` and a space (the `prefix` setting in `[plugins.kagi]`), such as `k rust`, offers
to search kagi.com in the browser, which uses your browser's Kagi session. With a
[Kagi API](https://kagi.com/api) token, it also shows Kagi's results in the panel once typing
pauses for 400 ms (`pause_ms`); each search is billed by Kagi. A query nothing
answers offers the same search, which reaches Kagi only when you press ↵ on it. The token lives in the
login keychain, never in the settings file; set it in the settings window, or from stdin, so it stays out of shell history,
and remove it the same way:

```sh
pbpaste | ~/Applications/Launcher.app/Contents/MacOS/Launcher secret set kagi.token
~/Applications/Launcher.app/Contents/MacOS/Launcher secret remove kagi.token
```

On Linux, the token lives in KWallet or GNOME Keyring: `wl-paste | launcher secret set kagi.token`.

## Documentation

- [Using the panel](docs/using-the-panel.md): results, details and keys.
- [Calculator](docs/plugins/calculator/_index.md) and [units](docs/plugins/calculator/units.md): what you can type, and what it gives.
- [Apps and System Settings](docs/plugins/apps-and-settings.md), [cron schedules](docs/plugins/cron.md), [JSON Web Tokens](docs/plugins/jwt.md), [developer tools](docs/plugins/devtools.md), the [dictionary](docs/plugins/dictionary.md) and [Kagi](docs/plugins/kagi.md).
- [Window management](docs/window-management.md): layouts and display moves.
- [Configuration](docs/configuration.md) and [command line](docs/command-line.md).
- [Architecture](docs/architecture.md): how it works inside.

## Contributing

See [Contributing](docs/contributing/_index.md), and [`AGENTS.md`](AGENTS.md) for the commands and coding guidelines.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT)
at your option.
