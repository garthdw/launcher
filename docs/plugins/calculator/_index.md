---
title: Calculator
description: Arithmetic, unit and currency conversion, and dates relative to now, typed straight into the panel.
page_type: concept
weight: 10
---

# Calculator

Type a calculation into the panel and the answer is the first result. ↵ copies it. There is no `=` to type and no mode to switch on. The row's icon says how Launcher read the query: arrows for a conversion, a clock for a date or time, and a calculator for the rest.

![100 N to lbf gives 22.4809 lbf](../../screenshots/units.png)

The calculator stays silent until a query makes sense as a calculation. A half-typed `2 +` or `sqrt(` shows nothing rather than an error, and so does a word such as `safari`, so app names still find apps.

## Arithmetic

| To | Type | Answer |
|----|------|--------|
| Add, subtract | `2 + 3 - 1` | `4` |
| Multiply | `3 * 4`, `3 x 4`, `3 × 4` | `12` |
| Divide | `6 / 4`, `6 ÷ 4` | `1.5` |
| Raise to a power | `2 ^ 10`, `2 ** 10` | `1024` |
| Take a percentage | `15% of 80` | `12` |
| Take a factorial | `10!` | `3 628 800` |
| Group | `(1 + 2) x (3 + 4)` | `21` |

Multiplication and division come before addition and subtraction. A power binds tighter than a minus sign, so `-2^2` is `-4`, and powers group from the right, so `2^3^2` is `512`.

Terms side by side multiply, so `2 pi` is `6.28319`. They bind tighter than `/`, so `1/2 m` is one over two metres.

### Numbers

- Decimals can start with a point: `.5`.
- `_` separates digits: `1_000_000`.
- `e` writes a power of ten: `1.5e3`, `1e-9`.
- `0x`, `0b` and `0o` start hexadecimal, binary and octal numbers: `0xff + 0b101` is `260`.

Commas aren't accepted, either between thousands or as a decimal point. Text such as `192.168.1.1` or `1.2.3` isn't a number, so IP addresses and versions don't turn into sums.

To show a whole number in another base, convert it to `hex`, `bin` or `oct`: `255 to hex` gives `0xff`.

### Functions and constants

Functions take their argument in brackets: `sqrt(16 m^2)` gives `4 m`.

| Functions | Notes |
|-----------|-------|
| `sqrt`, `cbrt` | Keep units whose powers divide evenly. |
| `abs`, `round`, `floor`, `ceil` | Keep the unit. |
| `exp`, `ln`, `log`, `log10`, `log2` | `log` is the natural logarithm. |
| `sin`, `cos`, `tan`, `asin`, `acos`, `atan` | Work in radians, unless you give an angle: `sin(30 deg)` is `0.5`. |

The constants are `pi` (`π`), `tau` (`τ`), `e`, and `c`, the speed of light.

## Units

To convert, put `to`, `in`, `as` or `->` between a quantity and the unit you want:

```text
100 km/h to mph        62.1371 mph
5 feet 11 inches to cm 180.34 cm
20 °C to °F            68 °F
1 GiB to MB            1073.74 MB
```

Units combine in any way that makes sense: `100 km / 2 h` gives `50 km/h`, and `3 m * 2 m` gives `6 m²`. A list of quantities of one kind adds up, as in `5 ft 11 in` and `3 hours 20 min`. Without a target, an answer keeps the units it came to.

Unit names forgive their case where that's unambiguous: `1 Km` is a kilometre. Where the case changes the meaning, the calculator takes what you typed, so `1 mW` is a milliwatt and `1 MW` a megawatt.

[Units](units.md) lists every unit, its spellings and the prefixes it takes.

## Currencies

Currencies convert at the day's reference rates from the European Central Bank:

```text
250 usd in eur
£20 to EUR
100 EUR + 5 €
5 €/kg
```

![250 usd in eur gives the amount in euros and the age of the ECB rates](../../screenshots/currency.png)

- Write a currency by its code, in capitals or in lowercase (`USD`, `usd`), or by its symbol before or after the amount (`$5`, `5 €`).
- `€`, `$`, `£` and `¥` are the euro, the American dollar, the pound and the yen, and `₹`, `₩`, `₺` and `₪` the rupee, won, lira and shekel.
- A bare foreign amount (`$50`, `50 usd`) converts into your Mac's region currency automatically, as does a trailing `in`, `to`, `as` or `->` (`$50 + $20 in`). Arithmetic stays in the currency you typed unless you convert it. Set `currency` under `[plugins.calculator]` in the [settings file](../../configuration.md#calculator) to pick another currency or `"none"` to turn this off.
- Answers round to the currency's smallest unit: two decimals for most, none for the yen, won and króna.
- The row says how old the rates are, such as `ECB rates from 18 h ago`. The ECB fixes its rates each weekday at 14:10 in Frankfurt, so on a Monday morning they're 2 days old. → shows when the ECB fixed them, in your time zone.

The calculator knows the currencies the ECB publishes rates for:

`EUR` `USD` `GBP` `JPY` `AUD` `BRL` `CAD` `CHF` `CNY` `CZK` `DKK` `HKD` `HUF` `IDR` `ILS` `INR` `ISK` `KRW` `MXN` `MYR` `NOK` `NZD` `PHP` `PLN` `RON` `SEK` `SGD` `THB` `TRY` `ZAR`

A currency missing from the day's rates gives no answer.

Launcher downloads the rates in the background, at most once a day, and keeps them in `~/Library/Caches/dev.dewet.launcher`. Offline, it uses the last rates it saved. Before it has any rates, a query in a currency other than the euro shows `Loading exchange rates…`, or `Exchange rates unavailable` if the download failed.

## Dates

`today`, `tomorrow` and `yesterday` are dates, and `now` is the current time. Add or subtract a span of time to get a date relative to them:

```text
now + 90 days
today - 2 weeks
tomorrow + 1 month
now + 3 hours
```

![now + 90 days gives a date in March](../../screenshots/date.png)

- A date moves by whole days, weeks, months or years. A month after 31 January is the last day of February.
- A time moves by the clock, so across a change to daylight saving time a day can be 23 or 25 hours.
- Dates and times are in the Mac's time zone. The detail of a time shows it in UTC too.
- ↵ copies a date as `2026-12-16`, and a time in ISO 8601 with its offset.

The calculator doesn't read weekday names, such as `next friday`, or written dates, such as `2026-01-01`.

### Unix time

A number of seconds between 2001 and 2286, such as `1795758014`, also shows the time it stands for. The same goes for a number of milliseconds in that range. It works with a span of time: `1795758014 + 1 day`. To get a Unix time back, convert to `unix` or `unix ms`: `today to unix` gives the start of today in seconds.

## Answers

- Answers show 6 significant digits. Whole numbers below 10¹⁵ show in full.
- A space groups the digits of numbers of 5 digits or more: `12 345`. ↵ copies the number without it.
- → opens the detail, which shows how the calculator read the query, and the answer at full precision when the copy rounds it.
- ⌘K offers other forms of the answer to copy:

| Answer | ⌘K also copies |
|--------|----------------|
| A number or quantity | The number without its unit or currency: `2 km to m` gives `2000`, and `10 eur` gives `10.00`. The answer at full precision: `1/3` gives `0.3333333333333333`. |
| A Unix time | The time it stands for, in ISO 8601. |
| A time | Its Unix time in seconds. |
| A date | The date as the panel shows it, such as `Wednesday, 16 December 2026`. |

The calculator's answer ranks above everything but an app whose name starts with the query, so `1pass` still finds 1Password.

## Limits

Numbers are 64-bit floating point, which holds integers exactly up to 2⁵³ and gives about 15 significant digits.

- Factorials take whole numbers from 0 to 170.
- A quantity with a unit takes only whole powers: `2 m ^ 0.5` gives no answer, but `sqrt(4 m^2)` does.
- Quantities of different kinds don't add up: `3 m + 2 s` gives no answer.
- Text that isn't a calculation, such as `x + 1` or `let x = 3`, gives no answer. There are no variables.

To turn the calculator off, set `enabled = false` under `[plugins.calculator]` in the [settings file](../../configuration.md#plugins).
