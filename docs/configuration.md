---
title: Configuration
description: Every setting in Launcher's settings file, and how to write a hotkey.
page_type: reference
weight: 80
---

# Configuration

Launcher works without a settings file. Press ⌘, in the panel, or search for `settings`, to open the settings window, which lists every setting with its description. The window writes each change to `~/.config/launcher/config.toml`, and the change takes effect at once. Only launch at login isn't in the file, because macOS keeps it.

The window's **About** page shows Launcher's version, its license, and the licenses of the software it includes.

To edit the file itself, press ⌥⌘, in the panel, or click the settings window's button for the file. Launcher first writes the file with every setting commented out at its default, then opens it in your editor. The settings window edits the same file, uncommenting a setting you change and commenting it out again when you set it back to its default.

To change a setting in the file, remove the `#` in front of it and edit its value. Leave the others commented out, so that a later version's defaults still reach them. Press ⌘R in the panel to read the file again.

```toml
hotkey = "cmd+space"
menu_bar = true

[plugins.kagi]
enabled = false

[window]
centre = "none"
```

## When a setting is wrong

If the file has a mistake, Launcher keeps the settings it had and shows an alert that names the line, such as:

```text
~/.config/launcher/config.toml: line 9: invalid type: string "no", expected a boolean
```

At launch, a file with a mistake gives the defaults, with the same alert.

Launcher also says when another app holds one of its hotkeys exclusively. It can't detect a clash with a macOS shortcut, such as Spotlight's ⌘Space: turn the macOS shortcut off in System Settings › Keyboard › Keyboard Shortcuts first. An app that holds a hotkey without exclusivity loses it to Launcher while Launcher runs.

On KDE Plasma, Launcher says which app or desktop shortcut has the hotkey, and leaves it alone. Choose another hotkey, or free it in System Settings › Keyboard › Shortcuts. A digit with `shift` doesn't work there.

The file starts with a `#:schema` line. Editors that read it, such as those using Taplo or the Even Better TOML extension, check and complete the file as you type.

## Top level

| Setting | Default | Does |
|---------|---------|------|
| `hotkey` | `"alt+space"`, or `"meta+space"` on Linux | Opens the panel. |
| `menu_bar` | `false` | On macOS, shows a menu bar item to open the panel, the settings window or the settings file, reload the settings, switch launch at login and quit. It takes about 2 MB, so it's off by default. |
| `check_plugin_updates` | `true` | Looks every three hours for [updates to the plugins](external-plugins/marketplace.md#update-plugins) you installed from the marketplace. `false` also stops turning off [revoked plugins](external-plugins/marketplace.md#act-on-a-revoked-plugin) until you open the marketplace. |
| `density` | `"comfortable"` | How much room each of the panel's rows takes. `"compact"` fits more results in shorter rows with smaller icons and text. |
| `opacity` | `75` | On Linux, how solid the panel's background is, from 0 to 100 percent, where the desktop blurs what's behind it. Lower shows more of the blur, and 100 shows none. On a desktop without blur, the panel is always solid. |
| `fallbacks` | `["kagi", "dictionary"]` | Rows offered when nothing answers a query, such as a web search for it, in this order. `"kagi"` offers to [search with Kagi](plugins/kagi.md), and `"dictionary"` shows the [definition](plugins/dictionary.md) of a single word. Name an external plugin's [fallback](external-plugins/reference.md#fallbacks) by the plugin's `name` and the fallback's `id`, joined by `.`, such as `"web-search.duckduckgo"`. Empty turns them off. |

## Hotkeys

A hotkey is modifiers and a key joined by `+`, with no spaces, such as `"ctrl+alt+left"`.

- Modifiers: `ctrl`, `alt` (or `opt`), `cmd` (or `meta`) and `shift`, in any order. Each hotkey needs `ctrl`, `alt` or `cmd`, so that it doesn't take over typing.
- Keys: a lowercase letter, a digit, `left`, `right`, `up`, `down`, `return`, `delete` or `space`. A letter or digit names the key in its place on an American keyboard, whatever your layout prints on it.

No two settings can use the same hotkey.

## `[plugins]`

Each plugin has a table of its own under `[plugins]`, which holds `enabled` and the plugin's settings. Every plugin is on unless its table sets `enabled = false`:

```toml
[plugins.jwt]
enabled = false

[plugins.calculator]
currency = "EUR"
```

| Table | Plugin |
|-------|--------|
| `[plugins.calculator]` | [Calculator](plugins/calculator/_index.md): arithmetic, units, currencies and dates |
| `[plugins.jwt]` | [JSON Web Tokens](plugins/jwt.md) |
| `[plugins.cron]` | [Cron schedules](plugins/cron.md) |
| `[plugins.devtools]` | [Developer tools](plugins/devtools.md): base64, URL encoding, JSON, hashes, UUIDs and colours |
| `[plugins.apps]` | [Apps](plugins/apps-and-settings.md#apps) |
| `[plugins.system_settings]` | [System Settings](plugins/apps-and-settings.md#system-settings) panes and settings |
| `[plugins.dictionary]` | [Dictionary](plugins/dictionary.md) |
| `[plugins.kagi]` | [Kagi web search](plugins/kagi.md) |

An [external plugin](external-plugins/_index.md) has a table by its `name` too, with `enabled` and the settings its `plugin.toml` declares. Launcher checks the table against them, so a setting the plugin doesn't declare, or a value it can't take, is a mistake like any other.

Earlier versions turned a plugin off with `kagi = false` under `[plugins]`, and kept settings in `[calculator]` and `[kagi]`. Launcher now rejects those, and its alert names each one's new place.

### Calculator

In `[plugins.calculator]`:

| Setting | Default | Does |
|---------|---------|------|
| `currency` | `"auto"` | Currency that bare foreign amounts (`$50`) and trailing conversions (`$50 + $20 in`) convert to. `"auto"` uses your Mac's region currency when the ECB publishes rates for it, `"none"` turns auto-conversion off, or use an ECB currency code such as `"EUR"`. |

### Dictionary

In `[plugins.dictionary]`:

| Setting | Default | Does |
|---------|---------|------|
| `prefix` | `"define"` | Asks for a definition when followed by a space and a word. One word, with no spaces. |

### Kagi

In `[plugins.kagi]`:

| Setting | Default | Does |
|---------|---------|------|
| `prefix` | `"k"` | Starts a Kagi search when followed by a space. One word, with no spaces. |
| `pause_ms` | `400` | How long typing must pause, in milliseconds, before a search goes to Kagi's API. From 100 to 5000. |

## `[window]`

Each [window action](window-management.md) has a hotkey. Set one to `"none"` to turn it off, or `enabled = false` to turn off them all, leaving the hotkeys to another window manager.

| Setting | Default |
|---------|---------|
| `enabled` | `true` |
| `left_half` | `"ctrl+alt+left"` |
| `right_half` | `"ctrl+alt+right"` |
| `top_half` | `"ctrl+alt+up"` |
| `bottom_half` | `"ctrl+alt+down"` |
| `top_left` | `"ctrl+alt+u"` |
| `top_right` | `"ctrl+alt+i"` |
| `bottom_left` | `"ctrl+alt+j"` |
| `bottom_right` | `"ctrl+alt+k"` |
| `first_third` | `"ctrl+alt+d"` |
| `centre_third` | `"ctrl+alt+f"` |
| `last_third` | `"ctrl+alt+g"` |
| `maximise` | `"ctrl+alt+return"` |
| `centre` | `"ctrl+alt+c"` |
| `restore` | `"ctrl+alt+delete"` |
| `next_display` | `"ctrl+alt+cmd+right"` |
| `previous_display` | `"ctrl+alt+cmd+left"` |

## Where Launcher keeps things

| Path | Holds |
|------|-------|
| `~/.config/launcher/config.toml` | The settings. |
| `~/.config/launcher/plugins/` | [External plugins](external-plugins/_index.md), one folder per plugin. |
| `~/.config/launcher/plugins.lock` | The exact version of each plugin installed from the marketplace. Keep it with your settings to [install the same ones on another Mac](external-plugins/marketplace.md#keep-the-same-plugins-on-every-mac). |
| `~/.config/launcher/data/` | What external plugins keep, one folder per plugin. |
| `~/.config/launcher/frecency` | How often and how recently you opened each app. |
| `~/.config/launcher/picks` | The same for each query you opened an app from. |
| `~/Library/Caches/dev.dewet.launcher`, or on Linux `~/.cache/launcher` | Exchange rates and the last check for plugin updates, which Launcher downloads again if they're gone, and on Linux the [dictionary](plugins/dictionary.md#download-the-dictionary-on-linux), which it offers to download again. |
| The login keychain, or on Linux KWallet or GNOME Keyring, service `dev.dewet.launcher` | Plugins' secrets, such as the Kagi API token. |

To keep the settings, plugins, their data and frecency somewhere else, set `LAUNCHER_CONFIG_DIR` to a folder. See the [command line](command-line.md#environment-variables).

The settings file doesn't hold launch at login, which the system keeps. See [Open at login](installation.md#open-at-login).
