# Runs in the foreground, so the app's log shows here; Ctrl-C quits. Stops a running copy
# first, since it holds ⌥Space. A query opens the panel with it: `just run '100 N to lbf'`.
# Bundle the app and run it
[macos]
run query="": build
    -pkill -x Launcher
    {{ if query == "" { "" } else { "LAUNCHER_OPEN=" + quote(query) } }} target/release/Launcher.app/Contents/MacOS/Launcher

# Build the app and run it
[linux]
run query="": build
    -pkill -x launcher
    {{ if query == "" { "" } else { "LAUNCHER_OPEN=" + quote(query) } }} target/release/launcher

# Bundle the app
[macos]
build:
    scripts/bundle

# A plain `cargo build` leaves the Linux shell out, as it needs Qt.
# Build the app
[linux]
build:
    cargo build --release -p launcher-linux

# Bundle the app, then check its memory and launch time against the budget in scripts/measure
[macos]
[positional-arguments]
measure *arguments:
    scripts/measure "$@"

# Build the app, then check its memory and launch time against the budget in scripts/measure-linux
[linux]
[positional-arguments]
measure *arguments:
    scripts/measure-linux "$@"

# Build the app and install it: in ~/Applications, or on Linux in ~/.local
install:
    scripts/install

# Keys by name with cmd+, opt+, ctrl+, shift+, or `--text '2 x 3'`; see scripts/press.swift, or press.py on Linux.
# Press keys in the open panel: `just press right down cmd+c`
[positional-arguments]
press *keys:
    scripts/press "$@"

# Lint the docs, check their links and build the site
docs:
    scripts/docs

# Preview the docs at http://localhost:1313
docs-serve:
    scripts/docs serve
