---
title: Dictionary
description: Define a word from the panel, with every sense, examples and synonyms, looked up on your computer.
page_type: guide
weight: 50
---

# Dictionary

Type `define` and a word, such as `define serendipity`, to see its first definition. ↵ copies it, and → shows the entry: every sense under its part of speech, with examples.

A single word that nothing else answers shows its definition too, without `define`. To stop that, take `"dictionary"` out of [`fallbacks`](../configuration.md#top-level) in the settings.

Launcher looks words up on your computer, so none of them leaves it.

## Dictionaries on macOS

Launcher uses the dictionaries turned on in the Dictionary app. To change them or their order, open Dictionary and choose **Dictionary › Settings**. The ⌘K menu opens the word in Dictionary.

## Download the dictionary on Linux

Linux comes with no dictionary, so Launcher uses [Open English WordNet](https://en-word.net), which is in English only. It downloads it once you agree:

1. Type `define` and a word.
2. Press ↵ on **Download the dictionary**. The download is 8 MB, and takes 24 MB on disk.

The definition shows once the download finishes. Other forms of a word find it as well, such as `define mice`.

The files live in `~/.cache/launcher`. Delete the folder `english-wordnet-2026-stardict` there to remove them.

## Change the prefix

Set it under `[plugins.dictionary]` in the [settings file](../configuration.md#dictionary):

```toml
[plugins.dictionary]
prefix = "def"
```
