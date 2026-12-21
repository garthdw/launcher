---
title: JSON Web Tokens
description: Paste a JSON Web Token to read its header, claims and times.
page_type: concept
weight: 40
---

# JSON Web Tokens

Paste a JSON Web Token (JWT) into the panel to read it. The row names the token's subject and whether it's still valid, such as `1234567890 · valid for 3 h` or `1234567890 · expired 2 d ago`. ↵ copies its claims as JSON.

![A decoded token's header, payload and times](../screenshots/jwt.png)

→ shows:

- The header, as JSON.
- The payload, as JSON, with the claims in the token's order.
- The times in `exp`, `iat` and `nbf`, in the Mac's time zone, and how long ago or how soon each is.

You can paste a whole `Authorization: Bearer …` header: Launcher takes the token from it.

Launcher doesn't check the signature, so anyone could have forged or altered a token that it reads. The detail says so above the header. The token doesn't leave your Mac.

To turn token decoding off, set `enabled = false` under `[plugins.jwt]` in the [settings file](../configuration.md#plugins).
