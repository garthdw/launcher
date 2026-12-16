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

Each row's subtitle ends with what its keys do:

- `↵ copies`: ↵ copies the answer, such as a calculation's result.
- `↵ opens`: ↵ opens an app, a System Settings pane or a web page.
- `→ details`: → opens the result's detail.

A grey row, such as `Loading exchange rates…`, is a notice: ↵ does nothing.

## Keys

| Key | In the list | In a detail |
|-----|-------------|-------------|
| ↓, ↑ | Pick the next or previous result, across groups. | Step through the sections and the links in them. |
| ↵ | Run the picked result and close the panel. | Open the picked link, or run the result. |
| → | Open the picked result's detail, when the cursor is at the end of the query. | |
| ←, Esc | | Go back to the list. |
| Esc | Close the panel. | |
| ⌘C | Copy the selected text of the query. | Copy the picked section or link, or the text you selected. |
| ⌘K | Show the picked result's [actions](#actions). | Show the result's actions. |
| ⌘, | Open the [settings file](configuration.md). | |
| ⌘R | Read the settings file again. | |
| ⌘Q | Quit Launcher. | |

⌘V, ⌘X and ⌘A paste, cut and select in the query as in any text field.

Pressing ⌥Space while the panel is open brings you back to the query, closing any detail.

## Actions

↵ runs a result's main action. ⌘K opens a menu of everything else the result can do, below its row:

1. The main action, such as Open. It starts highlighted, so ↵ runs it.
2. For an app or a file: Show in Finder, and copy its path.
3. For a web page: copy its address.
4. What the plugin offers. The [calculator](plugins/calculator/_index.md#answers) offers its answer without the unit, at full precision, and a Unix time as a date and time, or the other way round.

Choose an entry with ↑, ↓ and ↵, or click it. It runs and the panel closes, as ↵ does. Esc closes the menu. A grey notice has no menu.

## Details

A detail replaces the list with everything a plugin knows about the result: a calculation at full precision, the next runs of a cron schedule, the claims in a token. ⌘C copies the highlighted section as plain text, with the columns of a table separated by tabs. ⌘K shows the result's actions, as it does in the list.

![A cron schedule's description and next runs in UTC and local time](screenshots/cron.png)

## Mouse

- Point at a row to pick it, and click it to run it.
- In a detail, drag to select text, and click a link to open it.

## When the panel closes

The panel closes when you press Esc, run a result, or switch to another app. It stays open while a clipboard manager or another floating panel sits over it, so you can paste into the query.

Running a result clears the query. Otherwise the panel opens again on the query you left, selected, so typing replaces it.
