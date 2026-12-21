---
title: Window management
description: Lay out the frontmost window in halves, quarters and thirds, or move it to another display, with a hotkey.
page_type: concept
weight: 60
---

# Window management

Press a hotkey in any app to place its frontmost window. The panel doesn't need to be open.

Moving another app's windows needs the Accessibility permission. The first time you press a window hotkey, macOS asks for it. Turn Launcher on in System Settings › Privacy & Security › Accessibility, then press the hotkey again.

## Layouts

| Hotkey | Places the window |
|--------|-------------------|
| ⌃⌥←, ⌃⌥→ | In the left or right half |
| ⌃⌥↑, ⌃⌥↓ | In the top or bottom half |
| ⌃⌥U, ⌃⌥I | In the top left or top right quarter |
| ⌃⌥J, ⌃⌥K | In the bottom left or bottom right quarter |
| ⌃⌥D, ⌃⌥F, ⌃⌥G | In the first, centre or last third |
| ⌃⌥↵ | Across the whole screen |
| ⌃⌥C | In the middle, keeping its size |
| ⌃⌥⌫ | Back where it was before its first layout |
| ⌃⌥⌘→, ⌃⌥⌘← | On the next or previous display |

Layouts fill the part of the display that the menu bar and Dock leave free. Neighbouring windows meet without a gap or an overlap. Pressing a hotkey again places the window in the same place: it doesn't cycle through sizes.

⌃⌥↵ fills the screen but doesn't make the window full screen, so it stays on the same desktop as your other windows.

To change a hotkey, or turn one off, set it under `[window]` in the [settings file](configuration.md#window). `enabled = false` there turns off window management altogether.

## Restore

⌃⌥⌫ puts the window back where it was before its first layout or move. Launcher remembers that place until you restore the window, so a series of layouts all go back to the same start. It forgets it when it quits.

If the display the window started on has gone, the window takes the same place on the display it's on now, relative to the display's size.

## Displays

⌃⌥⌘→ and ⌃⌥⌘← move the window to the next display to the right or left, wrapping around at the end. Displays stacked above each other count from top to bottom. A window keeps its place on the display: a window in the left half goes to the left half of the next display.

## Windows that don't move

Launcher leaves some windows alone, and says why in its [log](installation.md#logs):

- Full-screen windows.
- Sheets, dialogs and palettes.
- An app that doesn't answer within a second.

Some apps keep a minimum size. When a window can't shrink to fit a layout, Launcher keeps it on the display at the size the app allows.
