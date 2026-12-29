---
title: Testing
description: The tests, the checks CI runs, and how to check a change in the real app.
page_type: guide
weight: 20
---

# Testing

Launcher has three kinds of automatic test, and a change also needs checking by hand in the real app.

| Tests | Where | Run with |
|-------|-------|----------|
| Rust unit tests | A `tests` module at the end of each crate's source file | `cargo test` |
| The plugins' heap | `crates/launcher-plugins/tests/memory.rs` | `cargo test` |
| What the Linux shell's panel does | `linux/src` | `cargo test -p launcher-linux`, which needs [Qt](https://github.com/garthdw/launcher/blob/main/AGENTS.md#commands) |
| The macOS shell's layout arithmetic | `macos/Tests` | `swift test --package-path macos`, after `scripts/bundle` |

To run one Rust test, give part of its name: `cargo test -p launcher-calc units`.

CI runs Clippy and the Rust tests on macOS and Linux, since both shells share the Rust crates. The Linux job also builds the Linux shell and [measures it](memory.md#measure-the-linux-shell). It runs `cargo fmt --check` on Linux, and the Swift tests and `scripts/docs` too.

## Write a test

- Test a plugin through its `query` and `detail`, with the queries a user would type. The test names say what the user sees, such as `a_plugin_restarts_when_its_own_settings_change`.
- Keep tests off your own settings and frecency: use a temporary folder, or set `LAUNCHER_CONFIG_DIR`.
- Logic belongs in Rust, where tests reach it without a screen. When the shell needs arithmetic of its own, put it in `PanelLayout`, which has no AppKit code.
- To fix a bug, first write a test that fails because of it.

Some app index tests wait for real folder events, for up to 10 seconds, and some read the Mac's own apps and System Settings panes. They can fail on a loaded machine. Run them again before you look for a bug.

## Check a change in the app

A change needs to work in the real app. Tests can't see what the panel draws, what ⌘C copies or how long the panel takes to open.

You need a screen that isn't locked, and the Accessibility permission for your terminal, which `scripts/press` needs to press keys.

1. Build and run the app with the panel open on a query:

   ```sh
   just run '100 N to lbf'
   ```

   Wait for the log to print `summon to focus`. The panel then has the keyboard.

2. Press keys in the panel:

   ```sh
   scripts/press right right     # open the detail
   scripts/press down cmd+c      # pick the next section and copy it
   scripts/press --text '2 x 3'  # type
   ```

3. Check the result:
   - Save the panel as a picture with `scripts/shot panel.png`, and look at it.
   - Copy a sentinel first with `printf before | pbcopy`, then read the clipboard with `pbpaste`.
   - Read the log in the terminal that runs the app.

4. Quit the app with `pkill -x Launcher`, or Ctrl-C in its terminal.

### Check the Linux shell

`scripts/kwin-session` runs a command in a KWin session of its own, with an empty home for settings. It draws to no screen, so it leaves your desktop alone. `scripts/press` and `scripts/shot` work only inside it, because KWin gives no app that power over your own session. They need Python and Spectacle.

1. Build the shell with `cargo build --release -p launcher-linux`.
2. Write the steps in a script, such as `check.sh`:

   ```sh
   LAUNCHER_OPEN='100 N to lbf' target/release/launcher &
   sleep 2
   scripts/press right right
   scripts/shot panel.png
   ```

3. Run it with `scripts/kwin-session bash check.sh`, and look at `panel.png`.

Keys have the same names as on a Mac, with `meta+` and `alt+` too. `scripts/press --move 640,240 --click` uses the pointer. Set `SCALE=1.5` or `OUTPUTS=2` to try other screens.

### What looks like a bug but isn't

- The panel opens with the query selected, so the first → moves the cursor to the end. A second → opens the detail.
- ↵ runs the result, clears the query and hides the panel. Start a new `just run` for the next check.
- AppleScript's `key code` sends keys to the frontmost app, never to the panel. Use `scripts/press`, which sends them as a keyboard does.
- Another window manager, such as Rectangle, can hold the ⌃⌥ hotkeys. To test window hotkeys alongside one, run with `LAUNCHER_CONFIG_DIR` set to a folder whose `config.toml` binds other hotkeys.
- Only one copy of Launcher can hold ⌥Space. `just run` quits the running copy first.

## Screenshots

A pull request with a visible change includes screenshots of the panel, before and after. Take them with `scripts/shot` from a run with an empty `LAUNCHER_CONFIG_DIR`, so that they show nothing of your own apps or settings, and look at each one before you attach it.

`scripts/screenshots` retakes the pictures in `docs/screenshots`, which the README and these docs show.
