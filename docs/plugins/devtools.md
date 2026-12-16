---
title: Developer tools
description: Encode and decode base64 and URLs in the panel.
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

## URL encoding

Type `urlencode` and the text to percent-encode it for any part of a URL. Launcher leaves letters, digits and `-`, `.`, `_` and `~` as they are:

```text
urlencode a b&c=d/é~-._
a%20b%26c%3Dd%2F%C3%A9~-._
```

Paste text with a percent escape, such as `%20`, to decode it:

```text
https://example.com/?q=caf%C3%A9%20au%20lait
https://example.com/?q=café au lait
```

Launcher decodes only text without spaces, as encoded text has none, and only when the result is text. A `+` stays a `+`: only forms write a space as `+`.

To turn the developer tools off, set `devtools = false` under `[plugins]` in the [settings file](../configuration.md).
