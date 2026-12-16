---
title: Developer tools
description: Encode and decode base64 in the panel.
page_type: concept
weight: 45
---

# Developer tools

The developer tools turn text from one form into another, such as base64 into the text it encodes. ↵ copies the result, and → shows all of it when it's too long for the row.

## Base64

Type `base64` and the text to encode it, in standard base64 with padding:

```text
base64 hello world
aGVsbG8gd29ybGQ=
```

Paste base64 to decode it. Launcher reads the standard and URL-safe alphabets, with or without padding:

```text
aGVsbG8gd29ybGQ=
hello world
```

Launcher decodes a pasted string only when it can't be an ordinary word:

- It has at least 8 characters.
- It has a digit or a symbol, or mixes capitals and lowercase letters after the first letter.
- It decodes to text, not other bytes.

A word that's base64 by chance, such as `Reminder`, shows nothing.

To turn the developer tools off, set `devtools = false` under `[plugins]` in the [settings file](../configuration.md).
