---
title: Measure memory
description: The memory budget, the two checks that hold Launcher to it, and how to measure a change fairly.
page_type: guide
weight: 30
---

# Measure memory

Memory is Launcher's main constraint, so these checks hold it to a budget:

- `crates/launcher-plugins/tests/memory.rs` counts the live heap of the plugins whose state doesn't depend on the machine: the calculator, JWT, cron and Kagi. It types a script of queries, checks the heap against 256 KB, and fails if the heap grows across repeat runs. It runs in CI with `cargo test`.
- `scripts/measure` checks the whole bundled app on your Mac.
- `scripts/measure-linux` checks the Linux shell, on your computer and in CI.

To check a change that adds a dependency or keeps state, run `scripts/measure` before and after it. Record what it measured in the pull request.

## Run the measurement

You need a screen that isn't locked, and the Accessibility permission for your terminal, which the script needs to press keys.

1. Run the script:

   ```sh
   just measure
   ```

   It builds the app, quits any running copy and launches the new build 6 times. A different number of runs or another query go after it: `just measure 10 'now + 90 days'`.

2. Read the table it prints. Each figure is the median of the runs after the first.

| Measure | Budget | What it is |
|---------|--------|------------|
| summon | 100 ms | From launch to the panel taking the keyboard. |
| open | 26 MB | Footprint with the panel open on the query. |
| hidden | 26.5 MB | Footprint after Esc hides the panel. |
| peak | 27 MB | The launch's highest footprint. |
| detail | 34.5 MB | Footprint with a tall detail open. |
| detail closed | 33.5 MB | Footprint after the detail closes and the panel hides. |
| detail peak | 107 MB | The highest footprint of the launch that opens the detail. |

Core Animation draws a detail taller than about 180 points on the GPU, which loads Metal. That's the cost the detail figures allow for.

The script fails if a median is over its budget. Raise a budget only deliberately, in the commit that needs it, and say why.

## Measure the Linux shell

`just measure` on Linux runs `scripts/measure-linux`, with the same arguments. It launches the shell in a KWin session of its own, so it needs no screen and leaves a running copy alone.

| Measure | Budget | What it is |
|---------|--------|------------|
| summon | 100 ms | From launch to the panel taking the keyboard. |
| open | 14 MB | Memory with the panel open on the query. |
| hidden | 14 MB | Memory after Esc hides the panel. |
| detail | 16 MB | Memory with a tall detail open. |
| closed | 14 MB | Memory after the detail closes and the panel hides. |

The script counts the memory that only the launcher holds. It leaves out the pages of files, such as Qt's libraries, which other apps share and Linux can read again. Tools that show the resident size (RSS) count those too, so they show much more.

## Compare builds side by side

The footprint depends on the Mac and on the system's state, so compare two builds in one session instead of against old figures:

1. Build and copy each version of `target/release/Launcher.app` to a folder of its own.
2. Measure them in turn, alternating, with the same query.

`scripts/measure` leaves out LaunchServices' `CoreServices` region, which grows by several MB in every app with the system's state. To see it for a running copy, run `footprint "$(pgrep -x Launcher)" | rg CoreServices`.

A large buffer that the app frees can stay in the footprint as `Malloc Large (empty)` until the allocator gives it back, sometimes a few runs later. To find where such a buffer came from, run the app with `MallocStackLogging=1`, then match the region's address in `malloc_history PID -allEvents`.

## Profile

To see where time or memory goes, build with full symbols and record with samply or Instruments:

```sh
cargo build --profile profiling
```
