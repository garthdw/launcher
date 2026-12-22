---
title: External plugins
description: Install plugins from the marketplace, or write your own in any language.
page_type: overview
weight: 75
---

# External plugins

External plugins add rows to the panel: static commands, prefix queries, search providers and fallbacks for queries nothing else answers. Each plugin is a folder under `~/.config/launcher/plugins/` holding a `plugin.toml` manifest and an executable in any language.

## Reviewed plugins

[The marketplace](marketplace.md) lists plugins that a reviewer has read. Press ⌘U in the panel to install, update and remove them. To share a plugin of yours, [list it there](list-a-plugin.md).

## Add a plugin yourself

Launcher looks for external plugins, and the programs listed in `requires`, when it starts. After you add or edit a plugin, or install a program it needs, press ⌘R in the panel to load it again.

Each plugin has a table by its name in the [settings file](../configuration.md#plugins), which turns it off with `enabled = false` and holds the settings its manifest declares. Press ⌘R after changing it:

```toml
[plugins.gh-repos]
enabled = false
org = "acme"
```

## Trust

Launcher doesn't sandbox external plugins. A plugin runs with your permissions, as your shell config does, so it can read and change any file you can, and run any program. It also has the permissions macOS gives Launcher, such as Accessibility. Add a plugin to `~/.config/launcher/plugins/` only if you trust its author, or have read its code. For a plugin from the marketplace, see [what a review covers](marketplace.md#what-a-review-covers).

Loading a manifest runs nothing. Launcher starts a plugin's executable only when you invoke a row, or pause typing for a dynamic prefix or provider.

## Your own plugins

- [Write a plugin](write-a-plugin.md): build a plugin step by step with a shell script and `jq`.
- [Plugin reference](reference.md): the manifest, the JSON Lines protocol, actions and process lifecycle.
- [List a plugin in the marketplace](list-a-plugin.md): get it reviewed, and release new versions.
- [Example plugins](https://github.com/garthdw/launcher/tree/main/examples/plugins): small plugins that each show a capability. Copy one's folder into `~/.config/launcher/plugins/` to try it.
