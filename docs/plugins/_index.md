---
title: Built-in plugins
description: What a plugin is, the plugins that come with Launcher, and how to turn one off.
page_type: overview
weight: 70
---

# Built-in plugins

Each plugin answers the queries it understands, and stays silent for the rest. Every plugin hears every query, and the panel shows each one's answers in a group of its own, best answer first.

| Plugin | Answers | Table |
|--------|---------|-------|
| [Calculator](calculator/_index.md) | Arithmetic, conversions between [units](calculator/units.md) and currencies, and dates relative to now. | `[plugins.calculator]` |
| [Apps and System Settings](apps-and-settings.md) | Apps by name, and the panes and settings of System Settings. | `[plugins.apps]`, `[plugins.system_settings]` |
| [Cron schedules](cron.md) | A pasted cron schedule, in words, with its next runs. | `[plugins.cron]` |
| [JSON Web Tokens](jwt.md) | A pasted token's header, claims and times. | `[plugins.jwt]` |
| [Developer tools](devtools.md) | `encode` or `decode` with text, in base64 and URL encoding; `hash`, `md5`, `sha1` or `sha256` with text; `uuid`; pasted base64, URL encoding or JSON; a colour in hex, `rgb()` or `hsl()`. | `[plugins.devtools]` |
| [Dictionary](dictionary.md) | `define` with a word, and a single word that nothing else answers. | `[plugins.dictionary]` |
| [Search the web with Kagi](kagi.md) | Queries that start with `k` and a space, and those that nothing else answers. | `[plugins.kagi]` |

All of them are on. To turn one off, set `enabled = false` in its table under `[plugins]` in the [settings file](../configuration.md#plugins), then press ⌘R in the panel:

```toml
[plugins.kagi]
enabled = false
```

A plugin that's off takes no memory and does no work in the background.

[Window management](../window-management.md) isn't a plugin: it answers hotkeys, not queries.

To add your own plugin in any language without rebuilding Launcher, see [External plugins](../external-plugins/_index.md). To build a native plugin into Launcher, see [Add a plugin](../contributing/adding-a-plugin.md).
