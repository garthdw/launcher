---
title: Units
description: Every unit the calculator knows, its spellings, and the prefixes it takes.
page_type: reference
weight: 10
---

# Units

The [calculator](_index.md) shows each unit by its first spelling in the table. A unit marked **P** takes the metric prefixes, such as `km` and `kilometre`.

## Prefixes

| Kind | Prefixes |
|------|----------|
| Metric | `Q`, `R`, `Y`, `Z`, `E`, `P`, `T`, `G`, `M`, `k`, `h`, `da`, `d`, `c`, `m`, `µ` (or `u`), `n`, `p`, `f`, `a`, `z`, `y`, and their names, from `quetta` to `yocto` |
| Binary, for data only | `Ki`, `Mi`, `Gi`, `Ti`, `Pi`, `Ei`, and `kibi` to `exbi` |

Bytes and bits take `k` and above and the binary prefixes. `bps` takes `k` and above.

## Units by quantity

| Quantity | Units |
|----------|-------|
| Length | `m` **P** (metre, meter); `ft` (foot, feet); `in` (inch); `yd` (yard); `mi` (mile); `nmi` (nautical_mile); `au`; `ly` (lightyear); `pc` **P** (parsec); `Å` (angstrom); `mil` (thou); hand; fathom; furlong; league |
| Mass | `g` **P** (gram, gramme); `t` (tonne, ton, metric_ton); short_ton; long_ton; grain; `ct` (carat); `lb` (lbs, pound); `oz` (ounce); `st` (stone) |
| Time | `s` **P** (sec, second); `min` (minute); `h` (hr, hour); `d` (day); week (wk); fortnight; month; year (yr); decade; century; millennium |
| Speed | `mph`; `kph` (kmh); `kn` (kt, knot); or any length over a time, such as `km/h` |
| Area | `ha` (hectare); acre; are; or any length squared, such as `m²` or `m^2` |
| Volume | `L` **P** (`l`, litre, liter); `gal` (gallon); imperial_gallon; `cc`; `bbl` (barrel); `qt` (quart); pint; cup; `floz` (fl_oz, fluid_ounce); `tbsp` (tablespoon); `tsp` (teaspoon) |
| Frequency | `Hz` **P** (hertz); `rpm`; `Bq` **P** (becquerel) |
| Force | `N` **P** (newton); `lbf` (pound_force); `kgf` (kilogram_force) |
| Energy | `J` **P** (joule); `cal` **P** (calorie); `Wh` **P** (watt_hour); `eV` **P** (electronvolt); `BTU`; therm; erg |
| Power | `W` **P** (watt); `VA` **P**; `var` **P**; `hp` (horsepower); `PS` (metric_hp) |
| Pressure | `Pa` **P** (pascal); `bar` **P**; `atm` (atmosphere); `psi`; `mmHg`; `torr`; `inHg` |
| Electricity | `A` **P** (ampere, amp); `Ah` **P**; `V` **P** (volt); `Ω` **P** (ohm); coulomb **P**; farad **P**; `S` **P** (siemens); `Wb` **P** (weber); `T` **P** (tesla); `H` **P** (henry) |
| Radiation, chemistry, light | `Gy` **P** (`gray`); `Sv` **P** (sievert); `kat` **P** (katal); `mol` **P** (mole); `cd` **P** (candela); `lx` **P** (lux); `lm` **P** (lumen); `sr` (steradian) |
| Data | `B` (byte); `bit` (`b`); `bps` |
| Angle | `rad` **P** (radian); `°` (deg, degree); arcmin; arcsec; `gon` (gradian); turn (rev, revolution) |
| Temperature | `K` **P** (kelvin); `°C` (degC, celsius, `C`); `°F` (degF, fahrenheit, `F`); `°R` (degR, rankine) |
| Count | percent; ppm; dozen |

Most names also take a plural, such as `metres` and `feet`.

## What each name means

Some names have more than one common meaning. The calculator picks one:

- `gal`, `pint`, `cup`, `floz`, `tbsp` and `tsp` are American measures. `imperial_gallon` is the British gallon.
- `ton` is the metric tonne. `short_ton` and `long_ton` are the American and British tons.
- `hp` is mechanical horsepower, and `PS` metric horsepower.
- `month` is a twelfth of an average year, and `year` is 365.2425 days, when converting. In [date sums](_index.md#dates) they follow the calendar.
- `C` and `F` are degrees. Spell out `coulomb` and `farad`.
- `c` is the speed of light, never Celsius.
- `nm` is a nanometre, unless only a newton-metre makes sense, as in `10 nm to ft lbf`. `ps` is a picosecond, unless only metric horsepower makes sense.
- `b` is a bit, but lowercase `kb`, `mb`, `gb`, `tb` and `pb` are bytes, as file sizes are often written. `Mb` and `Gb` stay bits, as network speeds are.
- `Nm` is a newton-metre, and `ftlb` or `ft-lb` a foot-pound.

## Temperatures

A temperature on its own converts with its offset: `20 °C to °F` gives `68 °F`. Inside a compound unit, such as `J/°C`, a degree is a step in temperature, with no offset. Adding a temperature in another unit adds a difference: `20 °C + 5 K` gives `25 °C`.
