# ADR-0002: Interval-Pruned Queries, O(1) RRULE Fast-Forward, and Arithmetic VALARM Skip

- **Status:** Accepted
- **Date:** 2026-12-04
- **Crate / Modules:** `crates/icaloxide-rrule/src/rrule/expander.rs`, `crates/icaloxide-rrule/src/query/mod.rs`, `crates/icaloxide-rrule/src/recurrence/series.rs`

## Context

Expanding recurring calendars (`RRULE`, `RDATE`, `EXDATE`, `RECURRENCE-ID`, `VALARM`) with `python-dateutil` + `recurring-ical-events` exhibits three algorithmic bottlenecks in production scheduling workloads:

1. **Linear stepping from `DTSTART`:** A weekly standup created in 2015 queried for a 1-week window in 2026 steps through ~570 historical periods before emitting a single occurrence — and pathological rules starting in 1970 with `FREQ=MINUTELY` can stall for seconds.
2. **Unbounded memory on `count()` and `after()`:** Materializing all occurrences into Python lists just to count 5 years of events (`200 series`) consumes **132.1 MB** of Python heap and **1,786.30 ms**, and asking for the "next 20 upcoming events" (`after()`) still performs heavy upfront expansion (**280.73 ms**).
3. **`VALARM REPEAT` amplification & DoS:** A repeating alarm (`REPEAT:10000000;DURATION:PT1M`) or narrow window query can trigger millions of redundant alarm evaluations.

## Decision

We designed `icaloxide-rrule` as a streaming, mathematically fast-forwarded query engine:

1. **$O(1)$ Mathematical Fast-Forward (`RRuleIter` in `rrule/expander.rs`):**
   - When `COUNT` is absent (where earlier occurrences do not affect the remaining count), `RRuleIter` computes the starting `period_idx` directly from `(window_start - dtstart) / interval` using Hinnant calendar math (`CalDate::to_days_since_epoch`), subtracting a 1-period safety margin to preserve exact `WKST`, `BYSETPOS`, and timezone-boundary semantics.
   - A deterministic `IterationBudget` (`max_periods`, `max_empty_periods`) guarantees that unsatisfiable rules (e.g., `FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30`) terminate cleanly rather than looping until year 9999.
2. **Sorted Singles with `prefix_max_end` + Min-Heap `AfterIter` (`query/mod.rs`):**
   - Non-recurring components are sorted by `(start_utc, end_utc)` with a precomputed `prefix_max_end` array so `between(start, end)` skips non-overlapping events in $O(\log n + k)$.
   - Streaming `after()` maintains a `BinaryHeap<Reverse<...>>` min-heap over single events and active series cursors, yielding occurrences chronologically in $O(S)$ memory across $S$ recurring series.
   - `count()` and `count_between()` tally occurrences purely inside Rust without constructing any Python `Occurrence` or `datetime` objects.
3. **$O(1)$ Arithmetic `VALARM` Window Skip & DoS Cap (`recurrence/series.rs`):**
   - `expand_alarms_for_parent_in_window` computes the exact `[first_idx..=last_idx]` repeat slice overlapping the query window via saturating integer division, and caps `VALARM` `REPEAT` expansion at `10_000` iterations to neutralize `REPEAT:10000000` DoS payloads.

## Consequences

### Positive
- **613.9x faster streaming `after()`:** Fetching the next 20 occurrences across 200 recurring series drops from **280.73 ms** to **0.46 ms** (**4.24 KB** vs. **8.2 MB** Python heap).
- **111.6x faster `count()` with 99.999% less Python heap:** Counting 5 years of occurrences drops from **1,786.30 ms** / **132.1 MB** to **16.00 ms** / **0.69 KB**.
- **Verified differential parity:** Tested continuously against upstream `recurring-ical-events 3.8.2` across 500+ randomized DST/EXDATE/override fuzz cases (`tests/test_torture_v08.py`, `tests/test_audit_v09.py`).

### Trade-offs & Mitigations
- **Fast-forward disabled when `COUNT` is set:** When `COUNT` is present, intermediate filtered periods (e.g., `BYMONTHDAY=31` skipping 30-day months) change how many occurrences have been emitted, so `RRuleIter` steps sequentially from `DTSTART` under `IterationBudget` protection.
- **Memory for `prefix_max_end` index:** Building a `CalendarQuery` allocates a compact sorted index over components; callers executing multiple queries on one calendar reuse a single `CalendarQuery` handle (`cal.query()`).
