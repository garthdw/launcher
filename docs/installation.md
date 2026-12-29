---
title: Installation
description: Install Launcher on macOS or Linux, keep its permissions between builds, and open it at login.
page_type: guide
weight: 10
---

# Installation

Launcher runs on macOS 26 or later. Release builds are for Apple silicon. On an Intel Mac, build Launcher from source.

On Linux, Launcher runs on Wayland, and on KDE Plasma first. [Build it from source](#install-on-linux).

## Install with Homebrew

```sh
brew install garthdw/tap/launcher
```

Then open Launcher, and press ⌥Space. The panel opens.

Homebrew also links `launcher`, for the [command line](command-line.md).

`brew upgrade` installs new releases. Each release has the same signature, so macOS keeps the Accessibility permission.

## Install the release

1. Download the zip from the [latest release](https://github.com/garthdw/launcher/releases/latest).
2. Unzip it, and move `Launcher.app` to `~/Applications` or `/Applications`.
3. Open Launcher. The app isn't notarised, so macOS blocks the first launch.
4. Choose **Open Anyway** in System Settings → Privacy & Security.
5. Press ⌥Space. The panel opens.

Instead of steps 3 and 4, you can remove the quarantine flag that macOS blocks the launch for:

```sh
xattr -dr com.apple.quarantine /Applications/Launcher.app
```

A copy that `gh release download` or `curl` fetches has no quarantine flag, so macOS doesn't block it.

To update, download the new release and replace the app. Each release has the same signature, so macOS keeps the Accessibility permission.

## Build from source

### Prerequisites

- Xcode 26 or later.
- [rustup](https://rustup.rs). It installs the Rust version the repository pins when you first build.
- [cargo-about](https://github.com/EmbarkStudios/cargo-about), which collects the licenses of the libraries Launcher uses. To install it, run `cargo install --locked cargo-about --features cli`.
- [just](https://github.com/casey/just), for the short commands. Each one also runs as a script in `scripts/`.

### Install

1. Clone the repository:

   ```sh
   git clone https://github.com/garthdw/launcher.git
   cd launcher
   ```

2. Build and install the app:

   ```sh
   just install
   ```

   This builds `Launcher.app`, quits any copy that's running, installs it as `~/Applications/Launcher.app` and opens it. It also links `~/.local/bin/launcher` to it, for the [command line](command-line.md), unless that file exists.

3. Press ⌥Space. The panel opens.

Launcher has no Dock icon and, unless you [turn it on](configuration.md), no menu bar item. Press ⌘Q in the panel to quit it.

To update, pull the latest changes and run `just install` again.

## Keep permissions between builds

macOS ties the Accessibility permission, which [moving windows](window-management.md) needs, to the app's code signature. Without a signing identity, every build gets a new one, and macOS asks for the permission again after each install. The same goes for access to the Kagi token in the keychain.

To keep the permission, sign the app with a certificate, such as the free Apple Development certificate that Xcode creates when you sign in under Xcode › Settings › Accounts.

1. List your signing identities:

   ```sh
   security find-identity -v -p codesigning
   ```

2. Set `MAC_APP_SIGN` to one, by its name or its hash, in your shell's profile:

   ```sh
   export MAC_APP_SIGN='Apple Development: Jane Doe (ABCDE12345)'
   ```

3. Run `just install` again, and grant the permission once more.

## Install on Linux

You need Qt 6.8 or later, [rustup](https://rustup.rs), and the development files of the libraries Launcher uses.

1. Install the libraries. On Arch Linux:

   ```sh
   sudo pacman -S --needed base-devel git qt6-base kguiaddons kio kwindowsystem layer-shell-qt wayland dbus
   ```

   On Fedora:

   ```sh
   sudo dnf install gcc-c++ git qt6-qtbase-devel kf6-kguiaddons-devel kf6-kio-devel kf6-kwindowsystem-devel layer-shell-qt-devel wayland-devel dbus-devel
   ```

   On Ubuntu 26.04 or later:

   ```sh
   sudo apt install build-essential pkg-config git qt6-base-dev libkf6guiaddons-dev libkf6kio-dev libkf6windowsystem-dev liblayershellqtinterface-dev libwayland-dev libdbus-1-dev
   ```

2. Clone the repository, then build and install Launcher:

   ```sh
   git clone https://github.com/garthdw/launcher.git
   cd launcher
   scripts/install
   ```

   This builds Launcher, stops any copy that's running, installs it as `~/.local/bin/launcher` with an entry in your desktop's menu, and starts it.

3. Press Meta+Space. The panel opens. If your desktop already uses those keys, [choose others](configuration.md).

To update, pull the latest changes and run `scripts/install` again.

To uninstall, quit Launcher with Ctrl+Q in the panel, then run:

```sh
launcher login off
rm ~/.local/bin/launcher ~/.local/share/applications/dev.dewet.launcher.desktop
rm ~/.local/share/icons/hicolor/*/apps/dev.dewet.launcher.png
```

Your settings stay in `~/.config/launcher`.

## Open at login

To open Launcher when you log in, press ⌘, in the panel and turn on **Launch at login** under **General**. Or run the installed copy's `login` command:

```sh
~/Applications/Launcher.app/Contents/MacOS/Launcher login on
```

`login off` turns it off, and `login status` says whether it's on. The menu bar item has the same switch, and so does System Settings › General › Login Items.

Only a copy in an Applications folder, such as `~/Applications`, can open at login. macOS keeps one login item for every copy of Launcher, so a build in `target/release` leaves it alone.

On Linux, press Ctrl+, in the panel and turn on **Launch at login**, or run `launcher login on`. Either adds that copy of Launcher to your desktop's autostart apps, where you can also turn it off.

## Logs

Launcher logs to `~/Library/Logs/launcher.log` when you open it from Finder, with `open` or at login. At launch, a log over 1 MB moves to `launcher.log.1`. On Linux, the log is `~/.local/state/launcher/launcher.log`, when your desktop starts Launcher.

To watch the log as you use the panel, run Launcher from a terminal instead, where it logs:

```sh
just run
```

`just run` builds the app, quits any copy that's running and runs the new build until you press Ctrl-C.
