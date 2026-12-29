---
title: Apps and System Settings
description: How Launcher finds apps and the panes and settings of System Settings, and how it ranks them.
page_type: concept
weight: 20
---

# Apps and System Settings

Type part of an app's name and press ↵ to open it. The same goes for the panes of System Settings, and many of the settings in them.

## Apps

On a Mac, Launcher finds apps in these folders, and in the folders one level inside them:

- `/Applications`
- `/System/Applications`
- `/System/Applications/Utilities`
- `/System/Library/CoreServices/Applications`, which holds Keychain Access
- `~/Applications`

It also finds the apps that come inside another, such as Instruments in Xcode.

Apps show under the names Finder gives them, in your Mac's language. When you install or remove an app, the list catches up within a few seconds. Launcher also checks the folders each time you open the panel.

On Linux, Launcher finds the apps your desktop's menu lists: the `.desktop` files in `~/.local/share/applications` and in the `applications` folder of each folder in `XDG_DATA_DIRS`. That includes apps from Flatpak and Snap. Launcher leaves out those that the menu hides, and those for another desktop. Names are in your language, and two apps with the same name show the names of their files instead.

### Matching

The letters you type must appear in the app's name in order, but not next to each other: `vsc` finds Visual Studio Code. Letters at the start of a word, and letters next to each other, count for more. Case and accents don't matter: `cafe` finds Café.

The panel lists up to 8 apps.

### Apps you open often

Launcher counts how often you open each app from the panel, and when you last did. Between apps that match a query about as well, the one you open more, and more recently, comes first. An app you opened in the last hour gets the biggest lift.

It also remembers what you typed when you opened an app. Open Calendar from `cal`, and `cal` lists Calendar ahead of an app you open more. Other queries aren't affected.

Opening an app never lifts it above a better answer from another plugin, such as the calculator's.

Launcher keeps the counts in `~/.config/launcher/frecency`, and what you typed in `~/.config/launcher/picks`, each for up to 500 entries. They stay on your computer. To start again, quit Launcher and delete the files.

## System Settings

On a Mac, type the name of a pane, such as `displays` or `disp`, to open it. Type the words of a setting, such as `night shift`, to open its pane at that setting.

![Searching bluetooth lists System Settings panes and an app](../screenshots/search.png)

- A setting matches when each word you type starts a word in its name, or is one of the words macOS lists for it in search. Settings need a word of at least 3 letters.
- Panes come before settings. Settings in Accessibility come last, as they often repeat a setting found elsewhere.
- The panel lists up to 5 panes and settings.

Launcher reads the panes and their settings from macOS once, at launch. They match what System Settings' own search finds, in your Mac's language.

### Plasma

Type the name of a page, such as `night light`, or one of the words KDE lists for it, such as `resolution` for Display Configuration, to open the page. The first 4 letters of a word are enough, such as `resolu`. Launcher reads the pages from Plasma once, at launch, in your language, and leaves out those for phones or X11.

Launcher doesn't find the settings of other Linux desktops.

## Turn them off

To turn either off, set `enabled = false` under `[plugins.apps]` or `[plugins.system_settings]` in the [settings file](../configuration.md#plugins).
