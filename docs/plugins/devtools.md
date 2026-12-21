---
title: Developer tools
description: Encode and decode base64 and URLs, reformat JSON, hash text, make UUIDs and convert colours, in the panel.
page_type: concept
weight: 45
---

# Developer tools

The developer tools turn text from one form into another, such as base64 into the text it encodes. Each result is a row: ↵ copies it, and → shows all of it when it's too long for the row.

## Encode

Type `encode` and the text, to see it in each encoding:

```text
encode a b&c=d/é~-._
YSBiJmM9ZC/DqX4tLl8=          Base64 encoded
a%20b%26c%3Dd%2F%C3%A9~-._    URL encoded
```

- Base64 is standard base64, with padding.
- URL encoding leaves letters, digits and `-`, `.`, `_` and `~` as they are, so that the result fits in any part of a URL.

An encoding that would leave the text as it is shows no row.

## Decode

Type `decode` and the text, to see what it decodes to in each encoding it can be:

```text
decode aGk=
hi    Base64 decoded
```

Launcher reads base64 in the standard and URL-safe alphabets, with or without padding. In URL encoding, a `+` stays a `+`: only forms write a space as `+`.

## Paste to decode

Paste encoded text without `decode`, and Launcher decodes it when it can't be anything else:

```text
https://example.com/?q=caf%C3%A9%20au%20lait
https://example.com/?q=café au lait    URL decoded
```

- Base64 needs at least 8 characters, a digit, a symbol, or capitals and lowercase letters after the first letter. A word that's base64 by chance, such as `Reminder`, shows nothing.
- URL encoding needs a percent escape, such as `%20`, and no spaces.
- Both must decode to text, not other bytes.

## JSON

Paste a JSON object or array to get two rows: the JSON pretty-printed, with two spaces of indent, and minified. Pasting `{"b":[1,2.50,1e3],  "a":{ }}` gives:

```json
{
  "b": [
    1,
    2.50,
    1e3
  ],
  "a": {}
}
```

```json
{"b":[1,2.50,1e3],"a":{}}
```

The pretty-printed row says what the JSON holds, such as `Object · 2 keys`, and → shows the JSON with its line breaks. Launcher changes only the whitespace, so keys keep their order and numbers keep their digits, such as `2.50` and `1e3`. JSON that's already in one of the forms shows only the other.

## Hashes

Type `hash` and the text, to see its MD5, SHA-1 and SHA-256 hashes in lowercase hex:

```text
hash abc
900150983cd24fb0d6963f7d28e17f72                                    MD5
a9993e364706816aba3e25717850c26c9cd0d89d                            SHA-1
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad    SHA-256
```

For one hash, type its name instead of `hash`: `md5`, `sha1` or `sha256`. The hash is of the text's UTF-8 bytes, from its first character to its last: spaces before or after the text aren't part of it.

## UUIDs

Type `uuid` to get two new UUIDs, written in lowercase with hyphens:

- **UUID v4** is random.
- **UUID v7** starts with the current time, so UUIDs made later sort after it.

Each time the query changes, the panel makes new ones. ↵ copies the one shown.

## Colours

Paste or type a colour as CSS writes it, to see it in the other forms, each row with a swatch of the colour:

![#ff8800 shows as rgb() and hsl() with orange swatches](../screenshots/colour.png)

Launcher reads:

- hex with a `#`: `#f80`, `#ff8800`, and either with alpha, such as `#ff880080`;
- `rgb()` and `rgba()`, with values from 0 to 255 or percentages;
- `hsl()` and `hsla()`, with the hue in degrees.

Write the values with commas, as in `rgb(255, 136, 0, 0.5)`, or with spaces and a `/` before the alpha, as in `rgb(255 136 0 / 50%)`. Launcher writes them with commas, which every tool reads, and adds the alpha only when the colour isn't opaque. A value out of range, such as `rgb(256, 0, 0)`, shows nothing.

To turn the developer tools off, set `enabled = false` under `[plugins.devtools]` in the [settings file](../configuration.md#plugins).
