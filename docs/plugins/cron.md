---
title: Cron schedules
description: Paste a cron schedule to read it in words and see when it runs next.
page_type: concept
weight: 30
---

# Cron schedules

Paste a cron schedule, from a crontab or from AWS, and the panel says when it runs. → shows its next 5 runs, in UTC and in the Mac's time zone. ↵ copies the description.

![A cron schedule's description and next runs in UTC and local time](../screenshots/cron.png)

| Schedule | Reads |
|----------|-------|
| `*/5 * * * *` | `Every 5 minutes` |
| `*/5 9-17 * * 1-5` | `Every 5 minutes, 09:00-17:59, Monday to Friday` |
| `0 10 * * sat-sun` | `At 10:00, Saturday and Sunday` |
| `0 10 1 */3 *` | `At 10:00, day 1 of the month, in January, April, July and October` |
| `0 10 * * 5#2` | `At 10:00, on the 2nd Friday of the month` |
| `cron(0 10 L * ? *)` | `At 10:00, on the last day of the month` |

## Crontab and AWS

Launcher reads two forms, and takes every schedule as UTC:

- A crontab line's 5 fields: minute, hour, day of the month, month and day of the week. Sunday is 0.
- An AWS schedule's 6 fields, with or without `cron(…)` around them: the same 5 and a year. Sunday is 1, and one of the two day fields must be `?`.

Days and months can be numbers or names, such as `MON-FRI` or `jul`.

## What isn't a schedule

So that sums don't turn into schedules, a crontab line without `cron(…)` needs a `*` in it, and Launcher ignores numbers that look like a product, such as `2 * 3 * 4`.

Launcher doesn't read:

- Schedules with a seconds field, as Quartz and Spring use.
- Shorthands such as `@daily`.

To turn cron schedules off, set `enabled = false` under `[plugins.cron]` in the [settings file](../configuration.md#plugins).
