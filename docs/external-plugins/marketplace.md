---
title: Install plugins from the marketplace
description: Find, install, update and remove reviewed plugins, and keep the same ones on every Mac.
page_type: guide
weight: 5
---

# Install plugins from the marketplace

The marketplace lists plugins that a reviewer has read. You install them from the settings window, or from a terminal with the [`plugin` commands](../command-line.md#commands). Their files are in [garthdw/launcher-plugins](https://github.com/garthdw/launcher-plugins).

## Install a plugin

Read [what a review covers](#what-a-review-covers) before you install your first plugin.

1. Press ⌘U in the panel, or select **Browse** under **Plugins** in the settings window.
2. Find a plugin by its name or description. **Source** opens the files of the reviewed version.
3. Click **Install**. Launcher says which programs the plugin needs and what it may do.
4. Confirm. The panel shows the plugin's rows at once.

If the plugin needs a program that you don't have, its rows stay hidden. Install the program, then press ⌘R in the panel.

To change what a plugin does, select it under **Plugins** in the settings window.

## Update plugins

Launcher checks for updates when you open the panel, at most every three hours. If there are any, the empty panel's search bar shows how many, such as `2 updates · ⌘U`.

1. Click the message, or press ⌘U. The marketplace lists the plugins to update first.
2. Click **Update** beside a plugin. If the new version renames or drops a setting, Launcher lists the changes to your settings file.
3. Confirm. Launcher keeps your values under the new names, and comments out settings that no longer exist.

To check now, open the marketplace, or press ⌘R there.

Launcher never updates a plugin by itself. To stop the checks, set [`check_plugin_updates = false`](../configuration.md#top-level).

## Remove a plugin

Click **Remove** beside the plugin, and confirm. Its settings and data stay, in case you install it again. Launcher deletes its secrets, such as API tokens, from the keychain. Launcher takes its rows out of `fallbacks` in the settings file.

To delete its data too, delete `~/.config/launcher/data/<name>/`.

The marketplace doesn't update or remove these plugins:

- **Edited**: you changed its files since you installed it. To get the marketplace's version, move its folder out of `~/.config/launcher/plugins/` and install it again.
- **Your own**: you added a plugin with the same name yourself.

## Act on a revoked plugin

The marketplace revokes a version that turns out to be harmful. If you have it, Launcher turns the plugin off at its next [check](#update-plugins): its rows go, and the empty panel shows `1 plugin turned off · ⌘U` in red. It stays off when you restart Launcher or go offline.

Press ⌘U to read the reason, then choose one:

- **Update**, if there's a newer version. The plugin turns on again.
- **Remove**.
- **Enable Anyway**, if you've read the reason and trust this version. Launcher still turns off any other version that the marketplace revokes. In a terminal, run `Launcher plugin enable <name>`.

Turning a plugin off doesn't undo what it already did. If it could read your files or accounts, change any passwords and tokens that it may have seen.

If you set `check_plugin_updates = false`, Launcher turns off revoked plugins only when you open the marketplace or run `Launcher plugin outdated`.

## Keep the same plugins on every Mac

Launcher records the exact version of each plugin you install in `~/.config/launcher/plugins.lock`, and which revoked ones you enabled. Keep that file and `config.toml` with your dotfiles. Launcher keeps either file a link if you link it from there.

On another Mac, put both files in `~/.config/launcher/`, then run:

```sh
Launcher plugin sync
```

`plugin sync` installs the versions in the file, and puts back any that differ. It leaves plugins that the file doesn't list, and refuses a version that the marketplace revoked, unless you enabled it anyway. To check the result, run `Launcher plugin list`, which shows `installed` beside each plugin.

## What a review covers

A reviewer reads every version before the marketplace lists it, and an automated scan looks for risky code. Launcher installs only the reviewed files: it checks their hash, and refuses any others.

This protects you from a plugin that changes after its review, even one kept in its author's repository. It doesn't protect you from these:

- **Mistakes in the review.** A reviewer and a scan can both miss harmful code.
- **What the plugin downloads or runs.** The review covers the plugin's own files. It doesn't cover the programs the plugin needs, or the sites it uses.
- **What the plugin can reach.** Launcher doesn't sandbox plugins. See [Trust](_index.md#trust).

To report a harmful plugin, follow the marketplace's [security policy](https://github.com/garthdw/launcher-plugins/security/policy).
