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
| `login on` | Opens this copy of Launcher at login. |
| `login off` | Stops opening Launcher at login. |
| `login status` | Prints `enabled`, `not registered`, `requires approval` or `not found`. |
| `config init` | Writes the settings file, with every setting commented out at its default. Refuses to replace a file that exists. |
| `settings` | Opens the settings window, or brings it to the front when it's open. |
| `plugin schema` | Prints the JSON schema for external plugins' `plugin.toml` manifests. |
| `secret set kagi` | Stores the Kagi API token, read from the first line of standard input, in the login keychain. Replaces a token already stored. |
| `secret remove kagi` | Removes the Kagi API token from the keychain. |

`login on` prints `requires approval` when macOS wants you to turn Launcher on in System Settings › General › Login Items.

## Exit status

| Status | Means |
|--------|-------|
| 0 | The command worked. `login status` always exits 0. |
| 1 | The command failed, and says why on standard error. `login on` and `login off` also exit 1 when the login item didn't end up as asked. |
| 64 | The command is unknown, or its arguments are wrong. It prints why, or its usage. |

## Environment variables

| Variable | Does |
|----------|------|
| `LAUNCHER_CONFIG_DIR` | Keeps the settings file, external plugins, their data and frecency in this folder, instead of `~/.config/launcher`. Use it to try settings, or to run Launcher without yours. |
| `LAUNCHER_OPEN` | Opens the panel at launch with this query, such as `LAUNCHER_OPEN='100 N to lbf'`. |
| `RUST_BACKTRACE` | Set to `1` to log a backtrace when a plugin crashes. |

Building the app reads two more:

| Variable | Does |
|----------|------|
| `MAC_APP_SIGN` | The identity that signs the app. See [Keep permissions between builds](installation.md#keep-permissions-between-builds). |
| `LAUNCHER_VERSION` | The app's version. Defaults to the version in `crates/launcher-ffi/Cargo.toml`. |
