# ADR-0003: Embedded IANA/VTIMEZONE Engine and Lazy PyO3 Compatibility Proxies

- **Status:** Accepted
- **Date:** 2026-12-04
- **Crate / Modules:** `crates/icaloxide-core/src/tz/`, `crates/icaloxide-py/src/lib.rs`, `python/icaloxide/compat/icalendar.py`

## Context

Real-world `.ics` feeds combine two notoriously fragile layers:

1. **Timezone fragmentation:** Calendars mix canonical IANA IDs (`America/New_York`), Outlook/Exchange Windows names (`Eastern Standard Time`, `Turkey Standard Time`), Thunderbird/Apple vendor prefixes (`/mozilla.org/20050126_1/...`, `/UTC`), POSIX-inverted offsets (`Etc/GMT+5`), and custom embedded `VTIMEZONE` blocks with historical DST `UNTIL` cutovers. Relying on OS timezone databases causes Windows and slim Docker containers to fail inconsistently unless external `tzdata` is configured.
2. **Drop-in adoption friction:** Python applications already built on `icalendar` and `recurring-ical-events` expect mutable dict-like `Component`/`Calendar` objects, `vDDDTypes`, `vRecur`, `Parameters`, `pickle`/`copy.deepcopy`, jCal (`RFC 7265`), and xCal (`RFC 6321`). Eagerly converting a Rust arena into thousands of Python wrapper objects would erase the speed and memory wins of Rust.

## Decision

We coupled an embedded Rust timezone engine with a two-tier lazy PyO3 boundary:

1. **Bundled IANA TZDB + CLDR Windows Map + Compiled `VTIMEZONE` (`icaloxide-core/src/tz/`):**
   - `jiff` with `tzdb-bundle-always` embeds the full IANA TZDB directly into `icaloxide-core`, guaranteeing identical DST gap/fold resolution across Linux, macOS, and Windows.
   - `windows.rs` and `registry.rs` normalize CLDR Windows TZIDs and leading-slash/vendor prefixes into canonical IANA identifiers.
   - `vtimezone.rs` compiles embedded `STANDARD`/`DAYLIGHT` observances (`DTSTART`, `RRULE`, `RDATE`) into sorted `Vec<TzTransition>` tables for $O(\log n)$ offset lookup.
   - On the Python side, `pyproject.toml` declares `tzdata>=2024.1; sys_platform == 'win32'` so returned Python `zoneinfo.ZoneInfo` objects resolve cleanly out of the box on Windows too, with per-calendar `ZoneInfo` object caching.
2. **GIL-Free Rust Execution + Lazy Handles (`icaloxide-py/src/lib.rs`):**
   - `Calendar.from_ical`, `CalendarQuery.between/at/count`, `RRule`, and `to_ical` release the Python GIL (`py.allow_threads`).
   - Native `Component` and `Occurrence` PyO3 classes are frozen handles wrapping `Arc<Calendar>` + `ComponentId(u32)`, materializing Python `datetime`, `str`, and `dict` objects strictly on field access.
3. **Copy-on-Write `icaloxide.compat` with Cached Rust Projection (`compat/icalendar.py`):**
   - `compat.Calendar` stays lazy (`is_lazy() == True`) as long as callers only read, query (`of(cal).between(...)`), or serialize (`to_ical(sorted=...)`) — keeping Rust speed (**99.9x** parse, **112.5x** count, **608.8x** streaming `after()`).
   - On the first in-place mutation (`ev["SUMMARY"] = ...`), the component materializes into Python dicts and caches its serialized Rust projection (`_rust_cache`), automatically invalidating via `_mark_dirty()` across property, `Parameters`, `vRecur`, and subcomponent edits.

## Consequences

### Positive
- **Zero-rewrite migration path:** Existing codebases swap `from icalendar import Calendar` / `import recurring_ical_events` to `from icaloxide.compat import Calendar, of` and immediately gain **30x–608x** speedups and **58.4%** lower RSS without rewriting business logic.
- **Deterministic cross-platform DST behavior:** Spring-forward gaps, fall-back `fold=0/1` disambiguation, and historical pre-2007 US `VTIMEZONE` rules match across Ubuntu, macOS, and Windows.
- **Full Python ecosystem interop:** `Component`, `Calendar`, `RRule`, `Parameters`, and `vRecur` support `pickle`, `copy.deepcopy`, and strict `.pyi` type stubs verified with `mypy.stubtest`.

### Trade-offs & Mitigations
- **Mutation-heavy compat workflows pay materialization cost:** Parse + mutate 1,000 events + `to_ical` yields **6.1x** (vs. **84x–100x** for read/query workloads) because Python dict objects must be constructed on write. Callers constructing new calendars from scratch can use the native Rust `CalendarBuilder` to stay entirely in Rust memory.
- **Crate size from bundled TZDB:** Enabling `jiff`'s `tzdb-bundle-always` increases compiled artifact size slightly (~250 KB) in exchange for zero-config reliability across every OS and minimal container.
