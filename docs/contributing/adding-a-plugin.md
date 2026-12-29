---
title: Add a plugin
description: The steps to add a plugin, from its crate to its setting, with the JWT plugin as the model.
page_type: guide
weight: 10
---

# Add a plugin

A plugin is a Rust crate that answers queries. The shells never choose plugins: `Launcher` in `launcher-plugins` starts the ones the settings turn on. A new plugin needs no change to the macOS shell unless it brings a new kind of icon or action.

`crates/launcher-jwt` is the smallest plugin, and the model for these steps. For one with background work, read `crates/launcher-apps` or `crates/launcher-kagi`.

## The `Plugin` trait

```rust
pub trait Plugin {
    fn name(&self) -> &'static str;
    fn query(&mut self, query: &str) -> Vec<Item>;
    fn detail(&mut self, _query: &str, _item: &Item) -> Vec<Section> { Vec::new() }
    fn actions(&mut self, _query: &str, _item: &Item) -> Vec<Action> { Vec::new() }
    fn ran(&mut self, _action: &Action) {}
    fn hidden(&mut self) {}
}
```

- `name` heads the plugin's group in the panel.
- `query` runs on the UI thread for every keystroke, so it must finish well inside a frame. It gets the query trimmed. Return nothing when the query isn't for this plugin.
- `detail` builds the sections that → shows, only when the user opens them. Each `Section` holds monospaced text or Markdown.
- `actions` adds the plugin's own entries to the ⌘K menu, only when the user opens it. `Plugins` already puts the item's own action first. It adds Paste for text to copy and Copy for text to paste. It adds Show in Finder and the path for a file, or the address for a web page, and drops repeats.
- `ran` says the shell ran one of this plugin's actions, from ↵ or from the menu, such as opening an app.
- `hidden` says the panel closed, so work for its query would go unseen.

Each `Item` has a title, a subtitle, an `Icon`, an `Action` (`Copy`, `Paste`, `Open`, `Reveal`, `OpenUrl`, `Fill`, `Invoke` or `Nothing`), whether it has a detail, and a relevance from 0 to 100.

- `Invoke` carries an `id`, which `Plugin::invoke` reads to tell the item's invocations apart, and a `title` for the ⌘K menu.
- Wrap an action that can't be undone in `Action::Confirm`, with a prompt, so it runs only on a second ↵. That works for the item's own action and for the plugin's ⌘K entries.

Every plugin scores relevance on one scale:

- 100 when the query can only mean this item, such as a pasted token.
- About 90 for a calculation, or an app whose name starts with the query.
- Lower for looser matches.

Don't name the keys in a subtitle: the shell adds `↵ copies` or `→ details`.

### Slow work

Do anything slow, such as reading the disk or the network, on a background thread ahead of time, never in `query`. Start the thread in a `start` constructor that takes a `ResultsChanged`, and call it when the results may have changed, so the shell asks again.

When a plugin's settings change, `Launcher` drops it and starts it again. Make dropping the plugin end its thread: hold shared state weakly from the thread, or give it a flag to stop on.

A panic in a plugin turns that plugin off and shows a notice, without taking down the others. The log names the thread and the place, but not the message, which could quote a token.

## Steps

1. Create the crate, `crates/launcher-NAME`. Copy `crates/launcher-jwt/Cargo.toml`, and name the library file after the crate instead of `lib.rs`:

   ```toml
   [lib]
   path = "src/NAME.rs"
   ```

   In `src/NAME.rs`, declare `pub const NAME: &str`, the plugin's struct and its `impl Plugin`, with tests at the end.

2. Add the crate to `[workspace.dependencies]` in the root `Cargo.toml`, and as a dependency of `crates/launcher-plugins/Cargo.toml`. The workspace finds every folder in `crates/`.

3. In `crates/launcher-plugins/src/plugins.rs`:
   - Add the plugin to `Place` and `PLACES`. Its place in `PLACES` decides where its results go when their relevance ties with another plugin's.
   - Add it to `PluginSettings`, with any settings of its own, as `Kagi` has. A change to those settings restarts the plugin.
   - Add an arm for it to `Place::name`, `Place::settings` and `PluginSettings::start`.
   - If queries for it start with a keyword, return the keyword from `Plugin::keyword`, so the panel colours it.
   - If it offers a row when nothing else answers, return the row from `Plugin::fallback`, and name it in `Place::fallback`. The user lists that name in `fallbacks`.
   - If it reads a secret with `launcher_secret::read`, describe it in `Plugin::settings` as a `SettingKind::Secret`, so `secret set <plugin>.<key>` can store it.

4. In `crates/launcher-config`, add the plugin's table to `PluginTables`, its `Default` and the `plugin_tables` reader:
   - A `Toggle` when `enabled` is all it has.
   - For settings of its own, a struct like `Kagi`, with `enabled`, `#[serde(default, deny_unknown_fields)]` and a check for each value that can be wrong.

5. Describe the plugin's settings in `Plugin::settings`, as `Kagi` does, and add an arm for it to `Place::section` in `crates/launcher-plugins/src/plugins.rs`. The arm holds the table's name, the plugin's icon and what the plugin does, which the settings window shows. Then run `cargo test` twice: the first run writes the plugin's table into `src/default.toml` and `config.schema.json` and fails, and the second checks the struct's defaults against them.

6. If the plugin's state doesn't depend on the machine, add it to `crates/launcher-plugins/tests/memory.rs`, with queries for it in the typing script.

7. Document the plugin, following [Writing docs](writing-docs.md):
   - A page in `docs/plugins/`, and a row in the [plugins overview](../plugins/_index.md).
   - A row in [Configuration](../configuration.md#plugins).
   - A line in the README, and in AGENTS.md's list of crates.

## A new icon or action

`Icon` and `Action` cross into Swift, so a new kind needs the shell too:

1. Add the variant in `crates/launcher-core/src/core.rs`.
2. Mirror it, and its conversion, in `crates/launcher-ffi/src/ffi.rs`.
3. Draw an icon in `macos/Sources/IconImage/IconImage.swift`. For an action, in `macos/Sources/Launcher/main.swift`, name its key in the subtitle, give it a title in the ⌘K menu (`Action.menuTitle`), and run it.
4. Run `scripts/bundle`, which writes the Swift bindings again.

The Linux shell needs the same, in `linux/src/view.rs` and `linux/src/panel.rs`, so prefer the kinds that exist.

## Check the plugin

1. Run the Rust checks: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.
2. Run `just measure` before and after, if the plugin keeps state or adds a dependency. See [Measure memory](memory.md).
3. Try it in the app, with the queries a user would type. See [Testing](testing.md#check-a-change-in-the-app).
