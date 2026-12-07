# icaloxide

[![CI](https://github.com/Pastalikek65/icaloxide/actions/workflows/ci.yml/badge.svg)](https://github.com/Pastalikek65/icaloxide/actions/workflows/ci.yml)
[![Python 3.9–3.14](https://img.shields.io/badge/python-3.9%20%7C%203.10%20%7C%203.11%20%7C%203.12%20%7C%203.13%20%7C%203.14-3776ab.svg)](pyproject.toml)
[![Rust 1.82+](https://img.shields.io/badge/rust-1.82%2B-ea580c.svg)](Cargo.toml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-MIT)

**Fast, low-memory iCalendar (`RFC 5545` / `7986` / `9073` / `7953`) parser, writer, and recurring event engine written in Rust for Python.**

`icaloxide` is a ground-up Rust replacement for the Python `icalendar` + `recurring-ical-events` stack, built with a compact arena AST, SIMD line scanning, zero-regex byte-level temporal parsing, embedded IANA/Windows/VTIMEZONE timezone compilation, $O(1)$ fast-forward `RRULE` expansion, and lazy PyO3 proxy objects.

## Measured Performance (`--release` vs `icalendar 7.3.2` + `recurring-ical-events 3.8.2`)

<p align="center">
  <img src="https://raw.githubusercontent.com/Pastalikek65/icaloxide/main/docs/assets/benchmark-speed.svg" alt="icaloxide vs icalendar and recurring-ical-events latency benchmark (log scale)" width="100%" />
</p>
<p align="center">
  <img src="https://raw.githubusercontent.com/Pastalikek65/icaloxide/main/docs/assets/benchmark-memory.svg" alt="icaloxide process RSS and Python heap memory comparison" width="100%" />
</p>

| Workload | Upstream Python | `icaloxide` (Native) | `icaloxide.compat` | Speedup (Native / Compat) | Python Heap (`upstream` vs `icaloxide`) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Parse 10,000 events (3.74 MB) | 1,924.47 ms | **18.55 ms** | **19.27 ms** | **103.8x / 99.9x** | 61.1 MB vs **0.16 KB** |
| Recurring `between()` 1y (200 series, 9,133 occs) | 500.45 ms | **7.56 ms** | **16.68 ms** | **66.2x / 30.0x** | 32.9 MB vs **1.57 MB** |
| Recurring `count()` 5y (200 series) | 1,786.30 ms | **16.00 ms** | **15.88 ms** | **111.6x / 112.5x** | 132.1 MB vs **0.69 KB** |
| Streaming `after()` next 20 (200 series) | 280.73 ms | **0.46 ms** | **0.46 ms** | **613.9x / 608.8x** | 8.2 MB vs **4.24 KB** |
| Serialize 5,000 events (`to_ical`) | 482.31 ms | **5.89 ms** | **5.73 ms** | **81.9x / 84.2x** | 16.5 MB vs **1.94 MB** |
| Parse + Mutate 1,000 events + `to_ical` | 243.42 ms | — | **39.97 ms** | **— / 6.1x** | 7.8 MB vs **5.1 MB** |

Process RSS memory for parsing a 10,000-event calendar drops from **61.31 MB** (`icalendar`) to **21.73 MB** (`icaloxide` Native, **64.6% reduction**) / **25.50 MB** (`icaloxide.compat`, **58.4% reduction**). See [benchmarks/RESULTS.md](benchmarks/RESULTS.md).

## Quick Start

### Modern Rust-First API

```python
import datetime
from zoneinfo import ZoneInfo
import icaloxide

cal = icaloxide.Calendar.from_ical(ics_bytes)
query = cal.query()

# Fast interval-pruned range query (GIL-free in Rust)
occurrences = query.between(
    datetime.date(2026, 1, 1),
    datetime.date(2026, 12, 31),
)
for occ in occurrences:
    print(occ.summary, occ.start, occ.end)

# Streaming chronological iterator over infinite RRULEs
for occ in query.after(datetime.datetime.now(datetime.timezone.utc), limit=10):
    print(occ.summary, occ.start)

# Standalone RFC 5545 RRULE evaluation (no VCALENDAR wrapper needed)
rule = icaloxide.RRule("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=6")
workdays = rule.all(datetime.datetime(2026, 1, 1, 9, 0, tzinfo=ZoneInfo("America/New_York")))
```

### Drop-In Compatibility API (`icalendar` & `recurring_ical_events`)

```python
import datetime
from icaloxide.compat import Calendar, of

cal = Calendar.from_ical(ics_bytes)
events = of(cal).between(datetime.date(2026, 1, 1), datetime.date(2026, 1, 31))
for ev in events:
    print(ev["SUMMARY"], ev["DTSTART"].dt)
```

## Architecture Highlights

- **Zero-Copy / Single-Pass Lexer**: Uses `memchr` SIMD scanning and fast-path line unfolding that borrows straight from input slices on unfolded lines while correctly unfolding UTF-8 sequences split across fold boundaries.
- **Compact Arena AST**: Interned `PropertyName`, `ParamName`, and `ComponentKind` enums eliminate thousands of heap string allocations; components live in a cache-friendly flat `Vec<ComponentNode>` arena.
- **Embedded IANA + CLDR Windows + `VTIMEZONE` Compiler**: Bundled `jiff` TZDB guarantees consistent timezone resolution on Windows, Linux, and macOS without external `tzdata`, plus compiled transition tables for custom `VTIMEZONE`s.
- **Interval-Pruned $O(1)$ Fast-Forward `RRULE` Engine**: Jumps directly to target windows when `COUNT` is absent, handles `RDATE` (including `VALUE=PERIOD`), dual-key `EXDATE`, `RECURRENCE-ID` (`RANGE=THISANDFUTURE` series splitting), nominal-day vs exact-hour DST `DURATION` (`P1D` vs `PT24H`), distinct cross-timezone `DTSTART`/`DTEND` spans, unbounded pre-1900/post-2100 finite queries, `VEVENT`/`VTODO`/`VJOURNAL`/`VFREEBUSY`/`VAVAILABILITY`/`AVAILABLE`/`VALARM`, `skip_bad_series`, cursor `Pages`/`Page` pagination, native Rust `busy_intervals()`/`free_intervals()`, and configurable DoS iteration budgets.
- **Lazy Python Proxies, Builder, Standalone `RRule`, RFC 9074 Alarms, jCal (`RFC 7265`), xCal (`RFC 6321`) & CLI**: `Calendar.from_ical(...)` and `parse_component(...)` run GIL-free in Rust; `icaloxide.RRule` evaluates standalone `RRULE` strings across `date`, UTC, and `ZoneInfo` DST transitions without building a calendar; `CalendarBuilder` constructs events (including `EXDATE`/`RDATE`/`STATUS`/`URL`), todos, journals, alarms, and sorted/unsorted iCalendar natively; `icaloxide.compat` covers full `icalendar 7.3.2` + `recurring_ical_events 3.8.2` (`Timezone.from_tzid`/`to_tz`, cached Rust projection with dirty invalidation, `Alarms` snooze/acknowledge, multi-calendar `of([...])`, occurrence mutations, `enums`, `errors`), plus a bidirectional `icaloxide` CLI (`view`, `validate`, `query --at/--free/--tz/--limit`, `convert --from auto/ical/jcal/xcal --add-missing-timezones --sorted`).

## Roadmap Status

- [x] **Phase 0**: Workspace, CI/CD, licensing, dual-crate Rust + Maturin (`abi3-py39`) build
- [x] **Phase 1**: `icaloxide-core` (Lexer, RFC 5545/7986/9073/7953 AST, zero-regex temporals, Strict/Lenient parser, 75-octet writer, lazy PyO3 bindings)
- [x] **Phase 2**: IANA TZDB + CLDR Windows TZID mapping + `VTIMEZONE` compiler & transition cache
- [x] **Phase 3**: `icaloxide-rrule` (`RRULE`, `RDATE`, `EXDATE`, `RECURRENCE-ID`, `THISANDFUTURE`, interval pruning index, `at`/`between`/`after`/`count`)
- [x] **Phase 4**: Full modern Python API + `icalendar` / `recurring_ical_events` drop-in `compat` layer
- [x] **Phase 5**: Differential verification against `icalendar` + `recurring-ical-events` & fuzz/stress tests
- [x] **Phase 6**: Speed & peak RSS memory benchmarks (`benchmarks/RESULTS.md`)
- [x] **Phase 7**: Final release workflow, `CHANGELOG.md`, and GitHub publication

## Documentation

- [Architecture Deep-Dive](docs/architecture.md)
- [ADR-0001: Compact Arena AST and SIMD Zero-Copy Unfolding](docs/adr/0001-compact-arena-ast-and-simd-zero-copy-unfolding.md)
- [ADR-0002: Interval-Pruned Queries, O(1) RRULE Fast-Forward, and VALARM Skip](docs/adr/0002-interval-pruned-o1-fast-forward-rrule-and-alarm-skip.md)
- [ADR-0003: Embedded IANA/VTIMEZONE Engine and Lazy PyO3 Compatibility Proxies](docs/adr/0003-embedded-tzdb-and-lazy-pyo3-compat-proxies.md)
- [Migration Guide (`icalendar` & `recurring-ical-events`)](docs/migration-guide.md)
- [Benchmark Report](benchmarks/RESULTS.md)
- [Roadmap](docs/ROADMAP.md)
- [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md)

## Oxide Ecosystem (Rust-Powered Python Accelerators)

`icaloxide` is part of the **Oxide Series** — drop-in Rust + PyO3 (`abi3`) replacements for CPU- and memory-bound Python libraries with zero runtime regressions and verifiable differential test suites:

| Library | Replaces | Highlights | Status |
| :--- | :--- | :--- | :--- |
| **[`dateoxide`](https://github.com/Pastalikek65/dateoxide)** | `dateparser` | 45x–7,200x faster (1T) / 30,711x (Rayon), 205 languages, zero ReDoS, embedded Umm al-Qura Hijri | [PyPI](https://pypi.org/project/dateoxide/) · [crates.io](https://crates.io/crates/dateoxide-core) |
| **[`icaloxide`](https://github.com/Pastalikek65/icaloxide)** *(this repo)* | `icalendar` + `recurring-ical-events` | 66x–613x faster parsing & RRULE queries, 64.6% lower RSS, arena AST, SIMD unfolding, embedded IANA TZDB | Beta (`v0.10.0`) |
| **[`phoneoxide`](https://github.com/Pastalikek65/phoneoxide)** | `phonenumbers` | 11.9x–26.8x faster (1T) / 45.4x–77.6x (Rayon, up to 5.03M/s), 1.5x less import RAM, 2.9x smaller Python heap, zero ReDoS, `libphonenumber v9.0.45` (`abi3-py39`) | Beta (`v0.1.0`) |

## Development

```bash
# Rust checks & tests
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Python virtual environment, release build, lint & tests
uv venv
uv pip install -e ".[dev]"
uv run maturin develop --release
uv run ruff check python tests benchmarks
uv run pytest -v
```

## License

Dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option.
