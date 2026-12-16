---
title: Installation
description: Build Launcher from source, install it, keep its permissions between builds, and open it at login.
page_type: guide
weight: 10
---

# Installation

Launcher runs on macOS 26 or later. There's no prebuilt download yet, so you build it from source.

## Prerequisites

- Xcode 26 or later.
- [rustup](https://rustup.rs). It installs the Rust version the repository pins when you first build.
- [just](https://github.com/casey/just), for the short commands. Each one also runs as a script in `scripts/`.

## Install

1. Clone the repository:

   ```sh
   git clone https://github.com/garthdw/launcher.git
   cd launcher
   ```

2. Build and install the app:

   ```sh
   just install
   ```

   This builds `Launcher.app`, quits any copy that's running, installs it as `~/Applications/Launcher.app` and opens it.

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

## Open at login

To open Launcher when you log in, run the installed copy's `login` command:

```sh
~/Applications/Launcher.app/Contents/MacOS/Launcher login on
```

`login off` turns it off, and `login status` says whether it's on. The menu bar item has the same switch, and so does System Settings › General › Login Items.

Run the copy in `~/Applications`: macOS opens the copy that registered, and the next build replaces the one in `target/release`.

## Logs

Launcher logs to `~/Library/Logs/launcher.log` when you open it from Finder, with `open` or at login. At launch, a log over 1 MB moves to `launcher.log.1`.

To watch the log as you use the panel, run Launcher from a terminal instead, where it logs:

```sh
just run
```

`just run` builds the app, quits any copy that's running and runs the new build until you press Ctrl-C.
