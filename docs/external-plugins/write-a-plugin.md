---
title: Write a plugin
description: Build an external plugin step by step with a shell script and jq.
page_type: guide
weight: 10
---

# Write a plugin

An external plugin is a folder with a `plugin.toml` manifest and an executable in any language. Launcher sends the executable a request as one line of JSON on stdin. The executable answers with one line on stdout: items to show, or an action for Launcher to run.

The manifest declares static commands and prefixes, so typing starts no process until you press ↵ or pause typing for a dynamic query. Plugins run with your permissions, without a sandbox. See [Trust](_index.md#trust).

This guide builds a plugin that searches GitHub repositories when you type `gh ` in the panel. It needs `gh` and `jq` on your login shell's `PATH`.

## Create the plugin

1. Create a folder for the plugin under `~/.config/launcher/plugins/`:

   ```sh
   mkdir -p ~/.config/launcher/plugins/gh-repos
   ```

2. In that folder, create `plugin.toml`. It adds a `gh ` dynamic prefix and a static command that fills it:

   ```toml
   name = "gh-repos"
   title = "GitHub"
   description = "Search GitHub repositories with gh"
   exec = "gh-repos"
   requires = ["gh", "jq"]
   pause_ms = 350

   [[command]]
   id = "fill-gh"
   title = "Search GitHub repositories"
   subtitle = "gh <query>"
   icon = "search"
   fill = "gh "

   [[prefix]]
   id = "repos"
   prefix = "gh "
   title = "Search GitHub: {arg}"
   icon = "search"
   dynamic = true
   min_chars = 2
   ```

3. Beside it, create the executable `gh-repos`. It reads one request and answers with matching repositories:

   ```sh
   #!/bin/sh
   read -r request
   id=$(printf '%s' "$request" | jq '.id')
   query=$(printf '%s' "$request" | jq -r '.query // ""')

   if [ -z "$query" ]; then
     jq -nc --argjson id "$id" '{id: $id, items: []}'
     exit
   fi

   repos=$(gh search repos --limit 8 --json fullName,description,url -- "$query") || exit 1

   printf '%s' "$repos" | jq -c --argjson id "$id" '{
     id: $id,
     items: [to_entries[] | {
       title: .value.fullName,
       subtitle: (.value.description // ""),
       icon: "code",
       relevance: (95 - .key * 3),
       action: {open_url: .value.url},
       actions: [{copy: .value.url}]
     }]
   }'
   ```

4. Make it executable:

   ```sh
   chmod +x ~/.config/launcher/plugins/gh-repos/gh-repos
   ```

5. Open the panel and press ⌘R to load the plugin.

## Check the result

1. Press ⌥Space and type `gh launcher`.
2. Pause briefly. The panel lists matching repositories under `GitHub`.
3. Press ↵ to open the selected repository in your browser, or ⌘K to copy its address.

If a manifest has a mistake, Launcher shows an alert naming the file and what's wrong. If a request fails, the panel shows the plugin's `error` message, or the last line it wrote to stderr.

To test the executable from a terminal without the panel, pipe a JSON Lines request into it:

```sh
printf '{"v":1,"id":1,"method":"query","contribution":"repos","query":"garthdw/launcher","context":{"platform":"macos"}}\n' \
  | ~/.config/launcher/plugins/gh-repos/gh-repos
```

```json
{"id":1,"items":[{"title":"garthdw/launcher","subtitle":"","icon":"code","relevance":95,"action":{"open_url":"https://github.com/garthdw/launcher"},"actions":[{"copy":"https://github.com/garthdw/launcher"}]}]}
```

## Go further

- Add `invoke` to a `[[command]]` or a non-dynamic `[[prefix]]` to run the executable only when you press ↵.
- Add a `[[provider]]` to answer queries without a prefix once typing pauses.
- Add a `[[fallback]]` to offer a row when nothing else answers, such as a search for the query.
- Ship an image as the plugin's own `icon`. See [Icons](reference.md#icons).
- Set `mode = "persistent"` to keep the executable running across requests, reading requests in a loop from stdin.
- Run `Launcher plugin schema` to print the JSON schema for `plugin.toml`.
- [List the plugin in the marketplace](list-a-plugin.md), so that others can install it.

[Plugin reference](reference.md) lists every manifest setting, request field, item field and action.
