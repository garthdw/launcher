---
title: List a plugin in the marketplace
description: Get your plugin reviewed and listed, release new versions, and change its settings safely.
page_type: guide
weight: 15
---

# List a plugin in the marketplace

Anyone can list a plugin, by pull request to [garthdw/launcher-plugins](https://github.com/garthdw/launcher-plugins). A reviewer reads every version before people can install it.

## Before you start

- [Write the plugin](write-a-plugin.md), and use it from `~/.config/launcher/plugins/` for a while.
- Check that it's made of scripts. The marketplace takes only text files and PNG images, up to 4 MB in all.
- Give the manifest a `title` and a `description` that say what the plugin does, including any site it sends data to.
- List every program it needs in `requires`, apart from those that come with macOS.

## Choose where the files live

- **In the marketplace's repository:** add the plugin's folder as `plugins/<name>/`. You license it as that repository is.
- **In your own repository:** add `external/<name>.toml`, which names one commit:

  ```toml
  repo = "https://github.com/you/your-plugin"
  commit = "0123456789abcdef0123456789abcdef01234567"
  path = "plugin"
  ```

  `path` is the folder that holds `plugin.toml`. Leave it out for the repository's root.

`<name>` is the `name` in `plugin.toml`.

## Open the pull request

1. Add one plugin on a branch, and commit it.
2. Run the checks that the marketplace's [contributing guide](https://github.com/garthdw/launcher-plugins/blob/main/CONTRIBUTING.md) describes. They install the plugin as Launcher does, and scan its code. The guide also says what a reviewer looks for.
3. Open the pull request. If the scan refuses something that the plugin needs, explain why in the description.

When the pull request merges, the marketplace publishes the plugin. To check, run `Launcher plugin search <name>`.

## Release a new version

Plugins have no version numbers: each reviewed set of files is a version.

1. Change the plugin's folder, or the `commit` that `external/<name>.toml` names.
2. If you renamed or dropped a setting, follow [the next section](#change-a-setting).
3. If the new version uses something that older Launchers don't have, set the oldest Launcher it works with in `launcher.toml`. People with an older Launcher keep the version they have.
4. Open a pull request. A reviewer reads the new version, as they did the first.

Launcher tells people about the update within hours of the merge, and installs it only when they ask.

## Change a setting

People have your settings in their `config.toml`, where a setting that the plugin doesn't declare is a mistake. An update therefore changes the file to match your new manifest:

- **Renamed settings and choices** keep their values if you list the old names in `renamed_from` and `renamed_choices`. See [Changing settings](reference.md#changing-settings).
- **Dropped settings** become comments, and their values stop working. A setting renamed without `renamed_from` counts as dropped.
- **Dropped fallbacks** leave `fallbacks`.

Launcher lists these changes before people confirm the update. Rename a setting or fallback only when the new name is worth interrupting them for.

A change to a setting's `default` reaches everyone who never set it, and Launcher doesn't list it. Say so in the pull request if it changes what the plugin does.
