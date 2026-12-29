---
title: Command line
description: The commands the Launcher binary runs from a terminal, and the environment variables it reads.
page_type: reference
weight: 90
---

# Command line

The binary inside the app, `Launcher.app/Contents/MacOS/Launcher`, runs these commands from a terminal and exits without opening the panel. Run the installed copy:

```sh
~/Applications/Launcher.app/Contents/MacOS/Launcher login status
```

Homebrew links the binary as `launcher`, and `scripts/install` links it as `~/.local/bin/launcher` unless that file exists, so with either you can type `launcher login status`.

Without a command, the binary starts Launcher. `--help` lists the commands, the environment variables and the folders this copy uses.

## Commands

| Command | Does |
|---------|------|
| `--help`, `-h`, `help` | Prints the version, the commands, the environment variables, and where the settings, plugins, their data, the cache and the log are. |
| `config --help`, `help config` | Prints the help for one command. |
| `toggle` | Opens the running Launcher's panel, or hides it. Linux only, for a desktop that gives apps no hotkeys: bind the command to a key in the desktop's settings. |
| `login on` | Opens this copy of Launcher at login. |
| `login off` | Stops opening Launcher at login. |
| `login status` | Prints `enabled`, `not registered`, `requires approval` or `not found`. On Linux, only the first two. |
| `config init` | Writes the settings file, with every setting commented out at its default. Refuses to replace a file that exists. |
| `settings` | Opens the settings window, or brings it to the front when it's open. |
| `plugin search [TEXT]` | Lists the marketplace's plugins, or those whose name, title or description contains the text. |
| `plugin install NAME` | Installs a plugin after saying what it needs, may do and changes in the settings file, or updates it to the marketplace's version. `--yes` skips the question. |
| `plugin remove NAME` | Removes a plugin that `plugin install` installed, with its secrets, keeping its settings and data. Offers to take its rows out of `fallbacks`, which `--yes` does without asking. |
| `plugin list` | Lists the plugins in `plugins.lock`, and the state of each: installed, missing or edited, and whether it's turned off. |
| `plugin enable NAME` | Turns on a plugin that's off because the marketplace [revoked its version](external-plugins/marketplace.md#act-on-a-revoked-plugin), after giving the reason. `--yes` skips the question. |
| `plugin outdated` | Checks for updates now. Lists the installed plugins that the marketplace has an update for, and those whose version it revoked, with the reason. Turns off the revoked ones, except any you enabled. Leaves out an update that needs a later Launcher, and a plugin whose files you changed. |
| `plugin sync` | Installs the plugins `plugins.lock` lists, at the same versions, such as [on another Mac](external-plugins/marketplace.md#keep-the-same-plugins-on-every-mac). Refuses a version the marketplace revoked, unless you enabled it. |
| `plugin hash FOLDER` | Prints the hash of a plugin's files, as the marketplace lists it. |
| `plugin schema` | Prints the JSON schema for external plugins' `plugin.toml` manifests. |
| `secret set NAME` | Stores a plugin's secret, such as `kagi.token`, in the login keychain, or on Linux in KWallet or GNOME Keyring. Reads it from the first line of standard input, and replaces one already stored. `secret set` alone lists the names. |
| `secret remove NAME` | Removes a stored secret, even one whose plugin you removed. |

On macOS, the `login` commands work only for a copy in an Applications folder, such as `~/Applications`, and fail for any other.

`login on` prints `requires approval` when macOS wants you to turn Launcher on in System Settings › General › Login Items.

The marketplace's plugins are in [garthdw/launcher-plugins](https://github.com/garthdw/launcher-plugins). You can also [browse them in the settings window](external-plugins/marketplace.md#install-a-plugin). A running Launcher loads the change after `plugin install`, `plugin remove`, `plugin enable` or `plugin sync`, and turns off what `plugin outdated` found revoked when you next open the panel.

## Exit status

| Status | Means |
|--------|-------|
| 0 | The command worked. `login status` exits 0 whether it's on or off. |
| 1 | The command failed, and says why on standard error. `login on` and `login off` also exit 1 when the login item didn't end up as asked. |
| 64 | The command is unknown, or its arguments are wrong. It prints why, or its usage. |

## Environment variables

| Variable | Does |
|----------|------|
| `LAUNCHER_CONFIG_DIR` | Keeps the settings file, external plugins, their data and frecency in this folder, instead of `~/.config/launcher`. On Linux, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and `XDG_STATE_HOME` also move the folders they name. Use it to try settings, or to run Launcher without yours. |
| `LAUNCHER_OPEN` | Opens the panel at launch with this query, such as `LAUNCHER_OPEN='100 N to lbf'`. |
| `LAUNCHER_REGISTRY` | The address of the marketplace's index, to try another. It must start with `https://`, or with `http://127.0.0.1` for one on this Mac. |
| `RUST_BACKTRACE` | Set to `1` to log a backtrace when a plugin crashes. |

Building the app reads two more:

| Variable | Does |
|----------|------|
| `MAC_APP_SIGN` | The identity that signs the app. See [Keep permissions between builds](installation.md#keep-permissions-between-builds). |
| `LAUNCHER_VERSION` | The app's version. Defaults to the version in `crates/launcher-ffi/Cargo.toml`. |
