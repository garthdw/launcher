---
title: Dictionary
description: Define a word from the panel, with its pronunciation and every sense, looked up on your computer.
page_type: guide
weight: 50
---

# Dictionary

Type `define` and a word, such as `define serendipity`, to see its pronunciation and first definition. ↵ copies the definition, and → shows the entry: every sense under its part of speech, then its phrases, each on a line of its own, and its origin.

A single word that nothing else answers shows its definition too, without `define`. To stop that, take `"dictionary"` out of [`fallbacks`](../configuration.md#top-level) in the settings.

Launcher looks words up on your computer, so none of them leaves it.

## Dictionaries on macOS

Launcher uses the dictionaries turned on in the Dictionary app. To change them or their order, open Dictionary and choose **Dictionary › Settings**. The ⌘K menu opens the word in Dictionary.

## Download the dictionary on Linux

Linux comes with no dictionary, so Launcher uses the English [Wiktionary](https://en.wiktionary.org), as [reader.dict](https://www.reader-dict.com) packs it. It downloads it once you agree:

1. Type `define` and a word.
2. Press ↵ on **Download the dictionary**. The download is 53 MB, and takes 68 MB on disk.

The definition shows once the download finishes. Other forms of a word find it as well, such as `define mice`, and a word that's also a form of another shows a row for each.

reader.dict updates its copy about twice a month. When you use `define`, Launcher asks its server at most once a day whether there's a newer one, without sending the word. If there is, **Update the dictionary** shows below the definitions: press ↵ on it to download the new copy in place of yours. Until you do, Launcher keeps the one it has.

The files live in `~/.cache/launcher/wiktionary-en`. Delete the folder to remove the dictionary.

## Change the prefix

Set it under `[plugins.dictionary]` in the [settings file](../configuration.md#dictionary):

```toml
[plugins.dictionary]
prefix = "def"
```
