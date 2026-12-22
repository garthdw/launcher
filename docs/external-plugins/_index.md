---
title: External plugins
description: Add your own plugins with a manifest and an executable in any language.
page_type: overview
weight: 75
---

# External plugins

External plugins add rows to the panel: static commands, prefix queries, search providers and fallbacks for queries nothing else answers. Each plugin is a folder under `~/.config/launcher/plugins/` holding a `plugin.toml` manifest and an executable in any language.

## Install a plugin

1. Press ⌘, in the panel to open the settings window, and select **Browse** under **Plugins**.
2. Find a plugin by its name or description. **Source** opens the files of the reviewed version.
3. Click **Install**. Launcher says which programs the plugin needs and what it may do, then asks you to confirm. The panel shows its rows at once.

The same page removes plugins. Removing one keeps its settings and data, and takes its rows out of `fallbacks` in the settings file. A plugin whose files you changed shows as **Edited**, and one of your own with the same name as **Your own**: the page leaves both alone.

The [`plugin` commands](../command-line.md#commands) do the same from a terminal.

A reviewer reads every version before the marketplace lists it, and Launcher installs only the reviewed files. A review can miss things, so read [Trust](#trust) first.

## Update plugins

Once a day, when you open the panel, Launcher checks whether the plugins you installed from the marketplace have a newer version. If any do, the empty panel's search bar shows how many, such as `2 updates · ⌘U`. Click it, press ⌘U, or search for `update plugins` to open the marketplace, which lists those plugins first. Launcher installs nothing until you click **Update** and confirm.

When a new version renames or drops a setting, the update changes your settings file to match, and lists the changes before you confirm.

The marketplace can revoke a version, such as one found to be harmful. If you have it, the panel says `1 plugin revoked`, and the marketplace page says why. Update or remove the plugin: Launcher doesn't turn it off by itself.

To check now, open the marketplace, or press ⌘R there. To stop the daily check, set [`check_plugin_updates = false`](../configuration.md#top-level).

## Add a plugin yourself

Launcher looks for external plugins, and the programs listed in `requires`, when it starts. After you add or edit a plugin, or install a program it needs, press ⌘R in the panel to load it again.

Each plugin has a table by its name in the [settings file](../configuration.md#plugins), which turns it off with `enabled = false` and holds the settings its manifest declares. Press ⌘R after changing it:

```toml
[plugins.gh-repos]
enabled = false
org = "acme"
```

## Trust

Launcher doesn't sandbox external plugins. A plugin runs with your permissions, as your shell config does, so it can read and change any file you can, and run any program. It also has the permissions macOS gives Launcher, such as Accessibility. Add a plugin to `~/.config/launcher/plugins/` only if you trust its author, or have read its code.

Loading a manifest runs nothing. Launcher starts a plugin's executable only when you invoke a row, or pause typing for a dynamic prefix or provider.

## Your own plugins

- [Write a plugin](write-a-plugin.md): build a plugin step by step with a shell script and `jq`.
- [Plugin reference](reference.md): the manifest, the JSON Lines protocol, actions and process lifecycle.
- [Example plugins](https://github.com/garthdw/launcher/tree/main/examples/plugins): small plugins that each show a capability. Copy one's folder into `~/.config/launcher/plugins/` to try it.
