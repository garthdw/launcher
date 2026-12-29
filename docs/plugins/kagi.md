---
title: Search the web with Kagi
description: Search Kagi's website from the panel, and see Kagi's results in it with an API token.
page_type: guide
weight: 60
---

# Search the web with Kagi

Start a query with `k` and a space, such as `k rust ownership`, to search with [Kagi](https://kagi.com). The first row opens the search on `kagi.com` in your browser, which uses your browser's Kagi session.

When nothing answers a query, Launcher offers to search Kagi for it, without the prefix. To stop that, take `"kagi"` out of [`fallbacks`](../configuration.md#top-level) in the settings.

Nothing else you type reaches Kagi: only queries that start with the prefix, and those you press ↵ on to search.

## Show results in the panel

With a token for [Kagi's Search API](https://kagi.com/api), the panel also shows up to 8 of Kagi's results under the first row. Kagi bills each search.

1. Create an API token in your Kagi account settings, and copy it.
2. Press ⌘, in the panel to open the settings window, and select **Kagi**.
3. Paste the token into **API token**, and click **Save**.
4. Open the panel and type `k` followed by a search.

Launcher stores the token in your login keychain. To store it from a terminal instead:

```sh
pbpaste | ~/Applications/Launcher.app/Contents/MacOS/Launcher secret set kagi.token
```

The command reads the token from its input, so the token stays out of your shell's history. Typed at a prompt instead, it asks for the token and doesn't show it.

On Linux, Launcher stores the token in KWallet or GNOME Keyring, whichever your desktop runs:

```sh
wl-paste | launcher secret set kagi.token
```

When you search with a locked wallet, your desktop asks you to unlock it, which closes the panel. Open the panel again to see the results.

The results appear once you stop typing for 400 ms. Each result opens its page, and → shows its snippet and address.

Launcher reads the stored token for each search and keeps no copy. It never writes the token to the settings file.

Version 0.2.0 and earlier stored the token as `kagi`. Launcher no longer reads that one: store the token again as `kagi.token`, then run `secret remove kagi`.

## Change the prefix or the pause

Set them under `[plugins.kagi]` in the [settings file](../configuration.md#kagi):

```toml
[plugins.kagi]
prefix = "kg"
pause_ms = 600
```

A longer pause sends fewer searches while you type, so it costs less.

## Remove the token

Click **Remove** beside **API token** in the settings window, or run:

```sh
~/Applications/Launcher.app/Contents/MacOS/Launcher secret remove kagi.token
```

## When results don't appear

| The panel says | Because |
|----------------|---------|
| Add a Kagi API token to see results here | Launcher has no token. ↵ opens the settings window, where you add one. |
| Kagi rejected the API token | The token is wrong or revoked. Store a new one in the settings window. |
| Can't reach Kagi | The Mac is offline, or Kagi didn't answer within 10 seconds. |
| Kagi couldn't search | Kagi answered with an error. The row shows Kagi's message. |
| Can't read the Kagi token | macOS refused access to the keychain item. On Linux, the wallet is still locked, or neither KWallet nor GNOME Keyring runs. The row says which. |

The browser row works in every case.
