# ADR-0001: Compact Arena AST and SIMD Zero-Copy RFC 5545 Unfolding

- **Status:** Accepted
- **Date:** 2026-11-27
- **Crate / Modules:** `crates/icaloxide-core/src/lexer/unfold.rs`, `crates/icaloxide-core/src/model/arena.rs`, `crates/icaloxide-core/src/model/known.rs`

## Context

Standard Python iCalendar parsers (`icalendar`) decode the entire byte stream into Python `str`, split and unfold lines via regex/string concatenation, and construct deeply nested Python `dict` trees where every component (`VEVENT`, `VALARM`), property name (`DTSTART`, `SUMMARY`), parameter name (`TZID`), and value allocates multiple heap objects.

On a real-world 10,000-event calendar (3.74 MB), this object-graph approach takes **1,924.47 ms** and allocates **61.1 MB** on the Python heap (**+61.31 MB** process RSS). Worse, non-compliant calendar generators (notably older Outlook/Exchange exports) sometimes insert RFC 5545 75-octet fold breaks (`\r\n `) in the *middle* of a multi-byte UTF-8 sequence, causing naive UTF-8-first decoders to fail or corrupt text.

## Decision

We built `icaloxide-core` around a single-pass byte lexer and a flat cache-friendly arena AST:

1. **SIMD Raw-Byte Unfolding Before UTF-8 Validation (`UnfoldIter` in `lexer/unfold.rs`):**
   - Physical line endings (`\r\n`, `\n`, `\r`) are scanned directly on `&[u8]` using `memchr::memchr2`.
   - When a logical content line is *not* folded (the common case), `UnfoldIter` borrows directly from the input slice as `Cow::Borrowed(&str)` with zero heap allocation.
   - When a logical line *is* folded, raw continuation bytes are concatenated into a reusable `scratch: Vec<u8>` buffer *before* UTF-8 validation — cleanly recovering multi-byte UTF-8 characters split across fold boundaries.
2. **Flat `ComponentArena` Indexed by `ComponentId(u32)` (`model/arena.rs`):**
   - All `VCALENDAR`, `VEVENT`, `VTODO`, `VALARM`, and `VTIMEZONE` nodes live contiguously in `Vec<ComponentNode>` instead of pointer-chasing trees or nested hash maps.
   - Each `Property` stores compact inline `SmallVec<[Parameter; 2]>` and `Parameter` stores `SmallVec<[CompactString; 1]>`, avoiding separate heap allocations for single-value parameters like `TZID=Europe/Istanbul`.
3. **Interned Enum Identifiers (`model/known.rs`):**
   - Standard RFC 5545/7986/9073/7953 component kinds (`ComponentKind`), property names (`PropertyName`), parameter names (`ParamName`), and value types (`ValueType`) are matched case-insensitively on a 64-byte stack buffer into compact enums; only `X-*` or unknown extensions fall back to `CompactString`.
   - Configurable DoS limits (`max_depth`, `max_components`, `max_line_bytes` in `ParseOptions`) guard against maliciously nested or unbounded inputs.

## Consequences

### Positive
- **103.8x faster parsing:** Parsing 10,000 events (3.74 MB) drops from **1,924.47 ms** (`icalendar`) to **18.55 ms** (`icaloxide` Native) and **19.27 ms** (`icaloxide.compat`).
- **64.6% lower process RSS:** Total process memory drops from **+61.31 MB** to **+21.73 MB** (and Python heap drops from **61.1 MB** to **0.16 KB**).
- **Split-UTF-8 resilience:** Broken client folds in CJK/emoji/Turkish text parse cleanly without raising `UnicodeDecodeError`.

### Trade-offs & Mitigations
- **Immutability of the parsed arena:** Arena nodes are optimized for read-heavy querying and serialization; in-place arbitrary dict mutation (required by `icaloxide.compat`) cannot mutate shared `Arc<Calendar>` arenas directly. ADR-0003 addresses this with copy-on-write lazy materialization and cached Rust projection invalidation.
- **No `O(1)` hash lookup by property name on a single node:** Linear scans over `Vec<Property>` are faster than hashing for typical iCalendar components (5–20 properties) due to L1 cache locality and integer enum comparison (`PropertyName`).
