---
title: Launcher
description: A keyboard launcher for macOS that calculates, converts, finds apps and settings, and lays out windows. Fast, native and light on memory.
page_type: overview
weight: 0
---

# Launcher

Launcher is a fast, native keyboard launcher for macOS. Press ⌥Space in any app, type, and press ↵.

![100 N to lbf gives 22.4809 lbf](screenshots/units.png)

It does a few things, and keeps out of the way the rest of the time, light on memory whether running or idle.

- Open apps, and the panes and settings of System Settings.
- Calculate, and convert units, currencies and times.
- Read cron schedules and JSON Web Tokens.
- Encode and decode base64 and URLs, and reformat JSON.
- Define words.
- Search the web with Kagi.
- Lay out windows with a hotkey.

## Getting started

1. [Install Launcher](installation.md).
2. Press ⌥Space and type `100 km/h to mph`.
3. Read [Using the panel](using-the-panel.md) for the keys.

To keep macOS from asking again for the Accessibility permission after each build, [sign the app](installation.md#keep-permissions-between-builds).

## Using Launcher

- [Installation](installation.md): build, install, sign, and open at login.
- [Using the panel](using-the-panel.md): results, details and keys.
- [Window management](window-management.md): layouts and display moves by hotkey.

## Built-in plugins

- [Calculator](plugins/calculator/_index.md): arithmetic, units, currencies and dates, with every [unit](plugins/calculator/units.md) it knows.
- [Apps and System Settings](plugins/apps-and-settings.md): what Launcher finds, and how it ranks it.
- [Cron schedules](plugins/cron.md) and [JSON Web Tokens](plugins/jwt.md): paste one to read it.
- [Developer tools](plugins/devtools.md): encode and decode base64 and URLs, reformat JSON, hash text, make UUIDs and convert colours.
- [Dictionary](plugins/dictionary.md): define a word, with every sense and examples.
- [Search the web with Kagi](plugins/kagi.md): in the browser, or in the panel with an API token.

## Reference

- [External plugins](external-plugins/_index.md): install them from [the marketplace](external-plugins/marketplace.md), or write your own in any language.
- [Configuration](configuration.md): every setting, and how to write a hotkey.
- [Command line](command-line.md): commands and environment variables.

## Working on Launcher

- [Architecture](architecture.md): how Launcher works inside, and why.
- [Contributing](contributing/_index.md): adding a plugin, testing, measuring memory and writing docs.
