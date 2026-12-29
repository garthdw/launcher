---
title: Plugin reference
description: The manifest format, JSON Lines protocol, actions and process lifecycle for external plugins.
page_type: reference
weight: 20
---

# Plugin reference

## Where Launcher finds plugins

Launcher scans `~/.config/launcher/plugins/` (or `$LAUNCHER_CONFIG_DIR/plugins/` when you set `LAUNCHER_CONFIG_DIR`) at start and on ⌘R. Launcher loads each immediate subfolder holding a `plugin.toml` file as one plugin.

- `enabled = false` in the plugin's table in `config.toml`, `[plugins.<name>]`, keeps it off.
- A plugin whose `requires` lists a command missing from your login shell's `PATH` stays hidden.
- A broken manifest reports its error in the settings alert without blocking other plugins.

## Manifest

Run `Launcher plugin schema` to print the JSON schema for `plugin.toml`.

| Setting | Default | Description |
|---------|---------|-------------|
| `name` | | Unique plugin name, which also names its table in `config.toml`, `[plugins.<name>]`, and its [data folder](#data). No `/`, and no `.` at the start. |
| `title` | `name` | Group header shown in the panel. |
| `description` | None | What the plugin does, shown under its settings in the settings window. The window draws inline Markdown such as `` `code` `` and `*emphasis*`, and keeps line breaks, so a TOML multi-line string can list items on lines of their own. A line starting with `- ` is a list item, drawn with a bullet. |
| `icon` | `"plugin"` | The plugin's [icon](#icons), shown for its rows that name none and beside its name in the settings window. |
| `exec` | | Executable name or path, found in the plugin folder first and then on your login shell's `PATH`. |
| `requires` | `[]` | Commands that must exist on your login shell's `PATH`, or the plugin stays hidden. |
| `mode` | `oneshot` | `oneshot` runs the executable per request; `persistent` starts it on first use and keeps it running. |
| `timeout_ms` | `5000` | How long to wait for each answer to a request, in milliseconds (100 to 120000). |
| `pause_ms` | `250` | Typing pause in milliseconds before dynamic queries run (50 to 5000). |
| `permissions` | `[]` | What the plugin may have Launcher do beyond the actions every plugin has. See [Permissions](#permissions). |
| `command` | `[]` | Static commands in `[[command]]` tables, fuzzy-matched without running the executable. |
| `prefix` | `[]` | Prefix rows in `[[prefix]]` tables. |
| `provider` | `[]` | Search sources in `[[provider]]` tables. |
| `fallback` | `[]` | Rows for queries nothing else answers, in `[[fallback]]` tables. |
| `setting` | `[]` | Settings the user sets in `config.toml`, in `[[setting]]` tables. See [Settings](#settings). |

### Commands

A `[[command]]` row fuzzy-matches against what you type. Each sets one of `fill`, `invoke` or `paste`.

| Setting | Description |
|---------|-------------|
| `id` | Unique command identifier. |
| `title` | Row title. |
| `subtitle` | Optional row subtitle. |
| `icon` | Optional [icon](#icons). Defaults to the plugin's. |
| `fill` | Text placed in the query field without running the plugin. |
| `invoke` | Contribution sent to the plugin when you press ↵. |
| `paste` | Text pasted into the app you were in without running the plugin, such as a snippet. |
| `confirm` | Asks before the command runs. See [Confirming](#confirming). |
| `busy` | Status text shown while `invoke` runs. Defaults to `Running…`. |
| `timeout_ms` | Optional timeout override. |

### Prefixes

A `[[prefix]]` matches queries starting with `prefix`. In `title`, `{arg}` becomes the trimmed text after `prefix`.

| Setting | Description |
|---------|-------------|
| `id` | Unique prefix identifier. |
| `prefix` | Text that starts the query, such as `"gh "`. |
| `title` | Row title. |
| `subtitle` | Optional row subtitle. |
| `icon` | Optional [icon](#icons). Defaults to the plugin's. |
| `dynamic` | When `true`, sends a debounced `query` with `{arg}` instead of invoking on ↵. Defaults to `false`. |
| `min_chars` | Minimum `{arg}` length for a dynamic query. Defaults to `0`. |
| `busy` | Status text shown while a non-dynamic `invoke` runs. Defaults to `Running…`. |
| `timeout_ms` | Optional timeout override. |

### Providers

A `[[provider]]` receives a debounced `query` once you type at least `min_chars` characters (default `2`).

| Setting | Description |
|---------|-------------|
| `id` | Unique provider identifier. |
| `min_chars` | Minimum query length before sending a `query`. Defaults to `2`. |
| `timeout_ms` | Optional timeout override. |

### Fallbacks

A `[[fallback]]` offers a row when nothing else answers the query, such as a search for it. It shows only once `fallbacks` in `config.toml` lists it as the plugin's `name` and its `id` joined by `.`, in the order that list gives:

```toml
fallbacks = ["web-search.duckduckgo"]
```

- The row shows when no plugin has a row to run, below any that only say something, such as an error. Launcher waits for every plugin still loading, so a provider's later results never replace it.
- The row needs no process. Pressing ↵ sends an `invoke` with the fallback's `id` as the contribution and the whole query as `arg`.

| Setting | Description |
|---------|-------------|
| `id` | Unique fallback identifier. |
| `title` | Row title. `{query}` becomes the query. |
| `subtitle` | Optional row subtitle. |
| `icon` | Optional [icon](#icons). Defaults to the plugin's. |
| `busy` | Status text shown while `invoke` runs. Defaults to `Running…`. |
| `timeout_ms` | Optional timeout override. |

The [web search example](https://github.com/garthdw/launcher/tree/main/examples/plugins/web-search) offers a DuckDuckGo search.

### Settings

A `[[setting]]` declares something the user can set in the plugin's table in `config.toml`, beside `enabled`:

```toml
[[setting]]
key = "org"
title = "Organisation"
description = "Whose repositories `repo <name>` opens."
type = "string"
default = "rust-lang"
```

```toml
# config.toml
[plugins.repos]
org = "acme"
```

| Setting | Description |
|---------|-------------|
| `key` | The setting's name in `config.toml` and in `context.settings`. No spaces or dots, and not `enabled`. |
| `title` | A short name for the setting. |
| `description` | Optional: what the setting does, in inline Markdown. |
| `type` | `bool`, `string`, `integer`, `choice` or `secret`. |
| `default` | The value until the user sets one, of the setting's type. A [secret](#secrets) has none. |
| `choices` | A `choice`'s values, as strings. |
| `min`, `max` | Optional bounds of an `integer`. |
| `optional` | Whether the plugin works without a `secret`. Defaults to `false`. |
| `renamed_from` | Optional: the keys that earlier versions of the plugin used for this setting. See [Changing settings](#changing-settings). |
| `renamed_choices` | Optional: a `choice`'s earlier values, each with the one that replaces it, such as `{ github = "gh" }`. |

- Every request carries each setting in `context.settings`, at the value the user set or its default. See [Requests](#requests).
- Launcher checks the plugin's table when it reads `config.toml`, at start and on ⌘R. A key the manifest doesn't declare is a mistake, as is a value of the wrong type, out of range or not among the choices. Like any other, it rejects the file with an alert naming the line.
- A change takes effect on the next request after ⌘R, or once the settings window writes it, for `persistent` plugins too.

The [repositories example](https://github.com/garthdw/launcher/tree/main/examples/plugins/repos) opens a repository in the organisation and on the site its settings name.

#### Secrets

A `secret` is text such as an API token, which Launcher keeps in the login keychain, or on Linux in KWallet or GNOME Keyring:

```toml
[[setting]]
key = "token"
title = "access token"
type = "secret"
```

The user stores it in the plugin's section of the settings window, or from a terminal under the plugin's name and the key:

```sh
pbpaste | Launcher secret set github-notifications.token
```

- Launcher reads it for each request and sends it in `context.settings`, over the plugin's stdin. It never puts it in an environment variable, an argument or the log.
- Until the user stores it, Launcher doesn't run the plugin for a request. A row shows the secret's `title` and how to store it.
- Set `optional = true` if the plugin works without it. Launcher then sends `null` until the user stores one.
- In `config.toml` it's a mistake, like a value of the wrong type.
- It can't have a `default` or a `renamed_from`. If you rename its key, the user has to store it again.

Pass it on with care: other users of the Mac can read a command's arguments. The [GitHub notifications example](https://github.com/garthdw/launcher/tree/main/examples/plugins/github-notifications) hands its token to `curl` over stdin.

#### Changing settings

When you rename a setting or a choice, say what it was:

```toml
[[setting]]
key = "owner"
renamed_from = ["org"]
title = "Owner"
type = "string"
default = "rust-lang"
```

When someone updates the plugin from the marketplace, Launcher changes `org` to `owner` in their `config.toml`, and keeps the value and any comments. It comments out a setting the new version dropped, or a value it no longer takes. If a `string` became a `secret`, its old value stays in that comment, so ask people to delete the line. Fallbacks the new version dropped leave `fallbacks`. The confirmation lists each change first, and no plugin code runs.

Keep old names in `renamed_from`, since someone can update from any earlier version. Launcher refuses an update that needs changes to a table written inline, such as `repos = { org = "acme" }`.

## Protocol

Launcher and the plugin exchange one JSON object per line over stdin and stdout.

### Requests

Launcher sends one request per line on stdin:

```json
{"v":1,"id":1,"method":"query","contribution":"repos","query":"launcher","context":{"platform":"macos","settings":{"org":"acme"},"data_directory":"/Users/me/.config/launcher/data/repos"}}
{"v":1,"id":2,"method":"invoke","contribution":"run","arg":"now","data":{"key":"value"},"context":{"platform":"macos","settings":{"org":"acme"},"data_directory":"/Users/me/.config/launcher/data/repos"}}
{"v":1,"id":2,"method":"cancel"}
```

- `query`: asks a dynamic `[[prefix]]` or `[[provider]]` for items.
- `invoke`: runs a `[[command]]`, a non-dynamic `[[prefix]]`, a `[[fallback]]`, or an item's `{"invoke": "..."}` action or ⌘K entry, with that entry's contribution. Includes `arg` for prefixes and fallbacks, and `data` when the item provided it.
- `cancel`: sent to a `persistent` plugin when the user types again, hides the panel or the request times out.

A `query` or `invoke` carries `context`:

- `platform`: `macos` or `linux`.
- `settings`: an object holding every [setting](#settings) the manifest declares, empty when it declares none.
- `data_directory`: the path of the plugin's [data folder](#data).

### Data

Each plugin has a folder to keep data in, such as a cache or history: `~/.config/launcher/data/<name>/`, or `$LAUNCHER_CONFIG_DIR/data/<name>/`. Launcher creates it before the first request, and sends its path in `context.data_directory`.

- Write there, not in the plugin's own folder, which holds only its manifest, code and icons.
- Launcher never deletes it. If you delete it, Launcher creates it again for the next request.

### Answers

A plugin writes one JSON object per line on stdout, repeating `id`:

```json
{"id":1,"items":[{"title":"Result","subtitle":"Details","icon":"search","relevance":90,"action":{"copy":"value"}}]}
{"id":2,"action":{"copy":"copied text"}}
{"id":2,"error":"Something went wrong"}
```

A `query` answers with `items` or an `error`. An `invoke` answers with one of:

- `action`: runs it and closes the panel, unless it's a `fill`. An answer with nothing else closes the panel too.
- `items`: shows them in place of the plugin's rows until the query changes, so ↵ can lead to a choice.
- `detail`: sections, as in an [item](#items), that open in the detail of the row the user chose; Esc goes back to that row. ↵ copies the detail's text, and ⌘K offers to invoke the row again. To choose what they do instead, add `action`, `actions` and `data` beside `detail`, as an item has them:

  ```json
  {"id":3,"detail":[{"title":"Reply","format":"markdown","text":"Rust is…"}],"action":{"invoke":"follow-up","title":"Continue"},"actions":[{"copy":"Rust is…"}],"data":{"chat":7}}
  ```

- `error`: shows the message in place of the plugin's rows.

Launcher skips non-JSON lines on stdout and shows the last line of stderr if the process exits without answering.

### Streaming

A slow answer, such as a reply from a language model, can show as it arrives. Add `"partial": true` to an answer and write another to the same `id` later; each replaces the one before, and the first answer without `partial` ends the request:

```json
{"id":3,"partial":true,"detail":[{"title":"Reply","format":"markdown","text":"Rust is"}]}
{"id":3,"partial":true,"detail":[{"title":"Reply","format":"markdown","text":"Rust is a language"}]}
{"id":3,"detail":[{"title":"Reply","format":"markdown","text":"Rust is a language for fast, reliable software."}]}
```

- Each answer carries everything to show, not just what's new.
- The loading bar shows until the last answer, in the panel and over an open detail.
- A `detail` opens with the first answer; if the user goes back, later answers don't open it again.
- An open detail shows each answer's sections for its item, and stays at the end of the text if the user scrolled there. Keep an item's `title` and `subtitle` the same throughout, as they say which item it is.
- An `action` without `detail` runs only as the last answer.
- An `error`, or the plugin exiting or timing out, ends the stream but keeps its last answer: the message shows below its rows, or as a last `Stopped` section of its detail.
- `timeout_ms` bounds the wait for each answer, so a reply that keeps arriving never times out.
- Launcher redraws at most every 50 ms, so a plugin can write as often as it likes.
- Typing again, closing the panel or a timeout stops the stream: Launcher sends a `persistent` plugin `cancel` and kills a `oneshot` one.

The [ping example](https://github.com/garthdw/launcher/tree/main/examples/plugins/ping) streams each reply into the detail as it arrives.

### Items

| Field | Default | Description |
|-------|---------|-------------|
| `title` | | Row title. |
| `subtitle` | `""` | Row subtitle. |
| `icon` | The contribution's | The row's [icon](#icons). |
| `relevance` | `80` | Score from `0` to `100`. |
| `action` | `"nothing"` | Primary action on ↵. |
| `actions` | `[]` | Extra actions shown in the ⌘K menu. |
| `detail` | `[]` | Detail sections: `{"title":"…","format":"mono"\|"markdown","text":"…"}`. |
| `data` | `null` | Arbitrary JSON echoed back when the item's `action`, or an entry of its `actions`, invokes the plugin. |

### Icons

The manifest and items take the same icons, written in TOML or JSON:

| Icon | Draws |
|------|-------|
| `"calculator"`, `"token"`, `"clock"`, `"search"`, `"warning"`, `"code"`, `"plugin"` | One of Launcher's symbols. |
| `{"image": "icons/repo.svg"}` | A PNG or SVG file in its own colours. |
| `{"image": "icons/repo.svg", "template": true}` | The image's shape alone, tinted like Launcher's symbols, so it suits light mode, dark mode and the selected row. |
| `{"file": "/path"}` | The icon Finder shows for that file, not the image in it. |
| `{"colour": "#ff8800"}` | A swatch of the colour. |

In a manifest:

```toml
icon = { image = "icon.svg", template = true }
```

- An image's path is relative to the plugin's folder. An item's image can also be an absolute path, such as a downloaded picture in a cache. A manifest's must be inside the folder.
- An image fits a square 28 points wide in a row, or 20 in the compact [density](../configuration.md), so make a PNG at least 56 pixels wide. A template image draws a little smaller, at the size of the symbols.
- Launcher reads an image each time it draws its row. The file can be at most 1 MB.
- An image that's missing, too large or unreadable shows the `"plugin"` symbol.

The [repositories example](https://github.com/garthdw/launcher/tree/main/examples/plugins/repos) ships a template icon.

### Actions

- `{"copy": "text"}`: copies text to the clipboard.
- `{"paste": "text"}`: pastes text into the app that was in front before the panel opened. Copies it instead without the `paste` [permission](#permissions).
- `{"open": "/path"}`: opens a file or folder.
- `{"reveal": "/path"}`: shows a file in Finder.
- `{"open_url": "https://…"}`: opens a web address.
- `{"fill": "text"}`: sets the query field and keeps the panel open.
- `{"invoke": "contribution"}`: invokes the plugin on ↵ with that contribution. Add `"title"` beside the key to name it in the ⌘K menu, as in `{"invoke": "quit", "title": "Quit"}`; without one, the menu shows `Run`.
- `"nothing"`: draws the row muted, or closes the panel when returned by `invoke`.

### Confirming

An action that can't be undone can ask before it runs. Add `confirm` beside the action's key, in an item's `action` or `actions`, or to a `[[command]]`:

```json
{"title":"Safari","action":{"open":"/Applications/Safari.app"},"actions":[{"invoke":"force-quit","title":"Force Quit","confirm":"Force quit Safari?"}]}
```

```toml
[[command]]
id = "clear"
title = "Clear Clipboard"
invoke = "clear"
confirm = "Clear the clipboard for good?"
```

- Text: the first ↵ shows it in place of the row's title, with `↵ again to confirm`.
- `true`: shows the row's title instead. `false` runs on the first ↵.
- A second ↵ within 3 seconds runs the action. Typing, moving the selection or closing the panel cancels.
- In the ⌘K menu, an entry that asks ends in `…`, and its question shows in the row.
- The action an `invoke` answers with runs straight away: the user already confirmed.

The [clipboard example](https://github.com/garthdw/launcher/tree/main/examples/plugins/clipboard) asks before it clears the clipboard.

### Permissions

A plugin lists in `permissions` the actions that act on other apps, which it can use only once it declares them:

```toml
permissions = ["paste"]
```

- `paste`: the `paste` action, and `paste` in a `[[command]]`. Without it, both copy the text instead. The [snippets example](https://github.com/garthdw/launcher/tree/main/examples/plugins/snippets) uses both.

## Processes

- Launcher resolves your login shell's `PATH` once in the background and passes it to plugin processes, with the plugin folder as the working directory.
- `oneshot` starts the executable for each request, writes one JSON line, closes stdin and kills the process on cancel or timeout. Launcher stops reading at the first answer that isn't [partial](#streaming).
- `persistent` starts the executable on first use and sends one JSON line per request without closing stdin. It sends `cancel` when a newer request replaces an older one, and restarts on ⌘R or after a crash.
