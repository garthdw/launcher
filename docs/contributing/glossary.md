---
title: Glossary
description: The terms that Launcher's code and docs use, each with one meaning.
page_type: reference
weight: 60
---

# Glossary

Each term has one meaning in the code and the docs. Use these words, and not their synonyms.

| Term | Means | Not |
|------|-------|-----|
| panel | The window that ⌥Space opens, with the query and the results. | window, popup, palette |
| query | What the user types in the panel. | search, input |
| result | One row in the panel. `Item` in the code. | entry, hit |
| group | The results of one plugin, under its name. | section |
| relevance | How well a result answers the query, from 0 to 100 on a scale every plugin shares. | score, rank |
| detail | What → shows for a result, made of sections. | preview, expanded view |
| section | One titled part of a detail. `Section` in the code. | |
| action | Something a result can do: copy, open, show in Finder, or nothing. ↵ runs its main action. `Action` in the code. | command |
| action menu | The menu ⌘K opens of everything a result can do, main action first. | context menu, actions panel |
| notice | A grey result with no action, which says why there's no answer yet. | error row |
| plugin | A crate that answers queries, such as the calculator. | extension, provider |
| marketplace | The reviewed external plugins listed in [garthdw/launcher-plugins](https://github.com/garthdw/launcher-plugins). The registry in the code. | store, catalogue |
| shell | The native app for one platform, which draws results and runs actions. The macOS shell is Swift, and the Linux shell is Rust and Qt. | frontend, UI |
| core | The shared Rust crates, and `launcher-core` in particular. | backend |
| hotkey | A key combination that works in any app, such as ⌥Space. | shortcut, keybinding |
| layout | Where a window hotkey puts a window, such as the left half. | snap, tile |
| settings file | `~/.config/launcher/config.toml`. | config, preferences |
| frecency | How often and how recently the user opened an app, which orders apps that match equally well. | |
| footprint | The memory macOS counts against an app, as Activity Monitor shows. | RSS, usage |
