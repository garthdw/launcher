---
title: Contributing
description: The guides for changing Launcher's code, checking a change in the real app, and writing docs.
page_type: overview
weight: 110
---

# Contributing

[AGENTS.md](https://github.com/garthdw/launcher/blob/main/AGENTS.md) covers the commands, the layout of the repository and the coding rules. These pages go into detail:

- [Add a plugin](adding-a-plugin.md): the steps for a new plugin, from crate to settings.
- [Testing](testing.md): the tests, and checking a change in the real app.
- [Measure memory](memory.md): the memory budget and how to check a change against it.
- [Writing docs](writing-docs.md): where a page goes, which type it is, and the style to follow.
- [Glossary](glossary.md): the terms that the code and docs use, each with one meaning.

Start with [Architecture](../architecture.md) to see how the parts fit together.

## Check a change

Before sending a change, run the checks that CI runs:

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
scripts/bundle && swift test --package-path macos
scripts/docs
```

A change needs to work in the real app, not only to pass the tests. See [Testing](testing.md#check-a-change-in-the-app).
