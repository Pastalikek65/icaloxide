"""Command-line interface for ``icaloxide``."""

from __future__ import annotations

import argparse
import datetime
import sys
from pathlib import Path
from typing import Optional, Sequence

import icaloxide
from icaloxide.compat import Calendar


def _parse_cli_date(raw: str) -> Union_dt:
    s = raw.strip()
    if "T" in s or "t" in s:
        if s.endswith(("Z", "z")):
            return datetime.datetime.fromisoformat(s[:-1]).replace(tzinfo=datetime.timezone.utc)
        return datetime.datetime.fromisoformat(s)
    return datetime.date.fromisoformat(s)


Union_dt = object


def _detect_input_format(path: Path, raw_bytes: bytes) -> str:
    ext = path.suffix.lower()
    if ext in (".json", ".jcal"):
        return "jcal"
    if ext in (".xml", ".xcal"):
        return "xcal"
    stripped = raw_bytes.lstrip()
    if stripped.startswith(b"["):
        return "jcal"
    if stripped.startswith(b"<"):
        return "xcal"
    return "ical"


def _load_compat_calendar(path: Path, from_fmt: str = "auto") -> Calendar:
    raw = path.read_bytes()
    fmt = _detect_input_format(path, raw) if from_fmt == "auto" else from_fmt.lower()
    if fmt == "jcal":
        return Calendar.from_jcal(raw)
    if fmt == "xcal":
        return Calendar.from_xcal(raw)
    cal = Calendar.from_ical(raw)
    if not isinstance(cal, Calendar):
        raise ValueError("expected VCALENDAR root component")
    return cal


def _cmd_view(args: argparse.Namespace) -> int:
    cal = icaloxide.Calendar.from_ical(Path(args.file), strict=args.strict)
    print(f"Calendar: {cal.name or '(unnamed)'} ({cal.prodid or 'no PRODID'})")
    print(f"Stats: {cal.component_stats()}")
    for ev in cal.events:
        start = ev.get("DTSTART")
        summary = ev.summary or "(no summary)"
        print(f"  [VEVENT] {start}  {summary}  uid={ev.uid or ''}")
    for td in cal.todos:
        due = td.get("DUE") or td.get("DTSTART")
        summary = td.summary or "(no summary)"
        print(f"  [VTODO]  {due}  {summary}  status={td.status or ''}")
    return 0


def _cmd_validate(args: argparse.Namespace) -> int:
    try:
        cal = icaloxide.Calendar.from_ical(Path(args.file), strict=True)
    except ValueError as exc:
        print(str(exc), file=sys.stderr)
        return 1
    issues = cal.validate()
    missing_tz = cal.missing_tzids()
    for line, msg in issues:
        print(f"line {line}: {msg}", file=sys.stderr)
    for tz in missing_tz:
        print(f"missing VTIMEZONE for TZID: {tz}", file=sys.stderr)
    if issues or (args.require_vtimezones and missing_tz):
        return 1
    print("OK")
    return 0


def _cmd_query(args: argparse.Namespace) -> int:
    if (args.busy or args.free) and not args.between:
        print("--busy and --free require --between START END", file=sys.stderr)
        return 2
    cal = icaloxide.Calendar.from_ical(Path(args.file))
    comps = [c.strip() for c in args.components.split(",") if c.strip()]
    q = cal.query(
        components=comps,
        skip_cancelled=args.skip_cancelled,
        default_tz=args.tz,
    )
    if args.at is not None:
        target = _parse_cli_date(args.at)
        occs = q.at(target)  # type: ignore[arg-type]
    else:
        start = _parse_cli_date(args.between[0])
        end = _parse_cli_date(args.between[1])
        if args.busy or args.free:
            intervals = (
                q.busy_intervals(start, end)  # type: ignore[arg-type]
                if args.busy
                else q.free_intervals(start, end)  # type: ignore[arg-type]
            )
            for iv_start, iv_end in intervals:
                print(f"{iv_start.isoformat()} -> {iv_end.isoformat()}")
            return 0
        occs = q.between(start, end)  # type: ignore[arg-type]

    if args.limit is not None and args.limit >= 0:
        occs = occs[: args.limit]
    for occ in occs:
        s_str = occ.start.isoformat() if occ.start is not None else "(undated)"
        e_str = occ.end.isoformat() if occ.end is not None else "(undated)"
        print(f"[{occ.name}] {s_str} .. {e_str} | {occ.summary or ''}")
    return 0


def _cmd_convert(args: argparse.Namespace) -> int:
    cal = _load_compat_calendar(Path(args.file), args.from_fmt)
    if args.add_missing_timezones:
        cal.add_missing_timezones()
    fmt = args.to.lower()
    if fmt == "ical":
        sys.stdout.write(cal.to_ical(sorted=args.sorted).decode("utf-8"))
    elif fmt == "jcal":
        print(cal.to_json())
    elif fmt == "xcal":
        print(cal.to_xcal())
    else:
        print(f"unsupported format: {args.to}", file=sys.stderr)
        return 2
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="icaloxide", description="Fast Rust iCalendar CLI")
    sub = parser.add_subparsers(dest="command", required=True)

    p_view = sub.add_parser("view", help="Display summary of events and todos")
    p_view.add_argument("file", help="Path to .ics file")
    p_view.add_argument("--strict", action="store_true", help="Use strict RFC 5545 parsing")
    p_view.set_defaults(func=_cmd_view)

    p_val = sub.add_parser("validate", help="Validate iCalendar file strictly")
    p_val.add_argument("file", help="Path to .ics file")
    p_val.add_argument("--require-vtimezones", action="store_true")
    p_val.set_defaults(func=_cmd_validate)

    p_q = sub.add_parser("query", help="Expand occurrences between dates or at a date/instant")
    p_q.add_argument("file", help="Path to .ics file")
    target_grp = p_q.add_mutually_exclusive_group(required=True)
    target_grp.add_argument("--between", nargs=2, metavar=("START", "END"))
    target_grp.add_argument("--at", metavar="DATE_OR_DT", help="Query a single date or instant")
    p_q.add_argument("--components", default="VEVENT")
    p_q.add_argument("--skip-cancelled", action="store_true")
    p_q.add_argument("--tz", help="Default TZID for floating dates/times and query bounds")
    p_q.add_argument("--limit", type=int, help="Maximum occurrences to print")
    iv_grp = p_q.add_mutually_exclusive_group()
    iv_grp.add_argument("--busy", action="store_true", help="Print merged busy UTC intervals")
    iv_grp.add_argument("--free", action="store_true", help="Print merged free UTC intervals")
    p_q.set_defaults(func=_cmd_query)

    p_conv = sub.add_parser("convert", help="Convert between ical, jcal, and xcal")
    p_conv.add_argument("file", help="Path to .ics, .json/.jcal, or .xml/.xcal file")
    p_conv.add_argument(
        "--from",
        dest="from_fmt",
        default="auto",
        choices=["auto", "ical", "jcal", "xcal"],
        help="Input format (default: auto)",
    )
    p_conv.add_argument("--to", required=True, choices=["ical", "jcal", "xcal"])
    p_conv.add_argument(
        "--add-missing-timezones",
        action="store_true",
        help="Embed standard VTIMEZONEs for referenced TZIDs before converting",
    )
    p_conv.add_argument(
        "--sorted",
        action="store_true",
        help="Sort properties canonically when outputting iCalendar",
    )
    p_conv.set_defaults(func=_cmd_convert)

    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
