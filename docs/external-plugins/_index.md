---
title: External plugins
description: Add your own plugins with a manifest and an executable in any language.
page_type: overview
weight: 75
---

# External plugins

External plugins add rows to the panel: static commands, prefix queries, search providers and fallbacks for queries nothing else answers. Each plugin is a folder under `~/.config/launcher/plugins/` holding a `plugin.toml` manifest and an executable in any language.

Launcher looks for external plugins, and the programs listed in `requires`, when it starts. After you add or edit a plugin, or install a program it needs, press ⌘R in the panel to load it again.

Each plugin has a table by its name in the [settings file](../configuration.md#plugins), which turns it off with `enabled = false` and holds the settings its manifest declares. Press ⌘R after changing it:

```toml
[plugins.gh-repos]
enabled = false
org = "acme"
```

## Trust

Launcher doesn't sandbox external plugins. A plugin runs with your permissions, as your shell config does, so it can read and change any file you can, and run any program. Add a plugin to `~/.config/launcher/plugins/` only if you trust its author, or have read its code.

Loading a manifest runs nothing. Launcher starts a plugin's executable only when you invoke a row, or pause typing for a dynamic prefix or provider.

## Your own plugins

- [Write a plugin](write-a-plugin.md): build a plugin step by step with a shell script and `jq`.
- [Plugin reference](reference.md): the manifest, the JSON Lines protocol, actions and process lifecycle.
- [Example plugins](https://github.com/garthdw/launcher/tree/main/examples/plugins): small plugins that each show a capability. Copy one's folder into `~/.config/launcher/plugins/` to try it.
