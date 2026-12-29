---
title: Using the panel
description: How to open the panel, pick a result, read its detail and act on it, by keyboard or mouse.
page_type: concept
weight: 20
---

# Using the panel

Press ⌥Space in any app to open the panel. Type a query, and the results appear below it as you type. Press ↵ to run the top result.

![Searching bluetooth lists System Settings panes and an app](screenshots/search.png)

The panel doesn't take the place of the app you were in: that app stays frontmost behind it. That's what lets the [window hotkeys](window-management.md) act on the right window.

## Results

Each plugin answers the query in its own group, such as Calculator, Apps or System Settings. The group with the best answer comes first. Each keystroke picks the first result.

A word that sends the query to one plugin, such as `define` or `hash`, changes colour once you type a space after it. So does an external plugin's prefix.

Each row's subtitle ends with what its keys do:

- `↵ copies`: ↵ copies the answer, such as a calculation's result.
- `↵ pastes`: ↵ pastes the answer into the app you were in, as if you'd typed it.
- `↵ opens`: ↵ opens an app, a System Settings pane or a web page.
- `→ details`: → opens the result's detail.

A grey row, such as `Loading exchange rates…`, is a notice: ↵ does nothing.

## Confirming

A result that can't be undone, such as clearing the clipboard, asks before it runs. The first ↵ turns its row into a question, such as `Clear the clipboard for good?`, with `↵ again to confirm` beside it. Press ↵ again within 3 seconds to run it. Typing, moving to another result or closing the panel cancels, and so does waiting: the row then shows the result again.

## Keys

| Key | In the list | In a detail |
|-----|-------------|-------------|
| ↓, ↑ | Pick the next or previous result, across groups. | Step through the sections and the links in them, scrolling through a long section. |
| ↵ | Run the picked result and close the panel. | Open the picked link, or run the result. |
| → | Open the picked result's detail, when the cursor is at the end of the query. | |
| ←, Esc | | Go back to the list. |
| Esc | Close the panel. | |
| ⌘C | Copy the selected text of the query. | Copy the picked section or link, or the text you selected. |
| ⌘K | Show the picked result's [actions](#actions). | Show the result's actions. |
| ⌘, | Open the [settings window](configuration.md). | |
| ⌥⌘, | Open the [settings file](configuration.md) in your editor. | |
| ⌘U | Open the marketplace, to [update plugins](external-plugins/marketplace.md#update-plugins). | |
| ⌘R | Read the settings file again. | |
| ⌘Q | Quit Launcher. | |

⌘V, ⌘X and ⌘A paste, cut and select in the query as in any text field.

Pressing ⌥Space while the panel is open brings you back to the query, closing any detail.

### Keys on Linux

On Linux, Meta+Space opens the panel. Press Ctrl wherever this page says ⌘, and Alt for ⌥. These things differ:

- `↵ pastes` copies the answer instead, because Wayland doesn't let an app type into another.
- Ctrl+U isn't there, and the settings window has no marketplace yet: [update plugins](external-plugins/marketplace.md#update-plugins) with `launcher plugin`.
- There's no menu bar item.

## Actions

↵ runs a result's main action. ⌘K opens a menu of everything else the result can do, below its row:

1. The main action, such as Open. It starts highlighted, so ↵ runs it.
2. For text to copy: paste it into the app you were in. For text to paste: copy it.
3. For an app or a file: Show in Finder, and copy its path.
4. For a web page: copy its address.
5. What the plugin offers. The [calculator](plugins/calculator/_index.md#answers) offers its answer without the unit, at full precision, and a Unix time as a date and time, or the other way round.

Choose an entry with ↑, ↓ and ↵, or click it. It runs and the panel closes, as ↵ does. An entry ending in `…` asks first: its question shows in the result's row, and ↵ there runs it, as in [Confirming](#confirming). Esc closes the menu. A grey notice has no menu.

Pasting puts the text on the clipboard and presses ⌘V for you, then puts back what the clipboard held a second later. Pressing ⌘V needs Launcher turned on under System Settings › Privacy & Security › Accessibility, as [window management](window-management.md) does. Without it, Launcher copies the text and says so.

## Details

A detail replaces the list with everything a plugin knows about the result: a calculation at full precision, the next runs of a cron schedule, the claims in a token. ⌘C copies the highlighted section as plain text, with the columns of a table separated by tabs. ⌘K shows the result's actions, as it does in the list.

![A cron schedule's description and next runs in UTC and local time](screenshots/cron.png)

## Mouse

- Point at a row to pick it, and click it to run it.
- In a detail, drag to select text, and click a link to open it.

## When the panel closes

The panel closes when you press Esc, run a result, or switch to another app. It stays open while a clipboard manager or another floating panel sits over it, so you can paste into the query.

Running a result clears the query. Otherwise the panel opens again on the query you left, selected, so typing replaces it.
