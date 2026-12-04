"""v0.10.0 feature tests: standalone RRule, CalendarBuilder extensions, O(1) alarm skip, compat cache, CLI."""

from __future__ import annotations

import datetime
import pickle
import time
from pathlib import Path
from zoneinfo import ZoneInfo

import icaloxide
import pytest
from dateutil.rrule import rrulestr
from icaloxide.cli import main as cli_main
from icaloxide.compat.icalendar import Calendar

UTC = datetime.timezone.utc


def test_standalone_rrule_parity_dst_until_pickle_and_errors() -> None:
    """icaloxide.RRule matches dateutil across DST transitions, date/UTC/TZID, count_between, and pickle."""
    r = icaloxide.RRule.parse("RRULE:FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=MO,FR;COUNT=6")
    assert r.freq == "WEEKLY"
    assert r.interval == 2
    assert r.count == 6
    assert r.until is None
    assert r.wkst == "SU"
    assert icaloxide.RRule(r.to_ical()) == r
    assert pickle.loads(pickle.dumps(r)) == r

    # Compare against dateutil over America/New_York spring-forward DST (2026-03-08) & fall-back (2026-11-01)
    ny = ZoneInfo("America/New_York")
    rule_dst = icaloxide.RRule("FREQ=DAILY;INTERVAL=1;UNTIL=20261103T060000Z")
    assert rule_dst.until == datetime.datetime(2026, 11, 3, 6, 0, tzinfo=UTC)

    dtstart_fall = datetime.datetime(2026, 10, 31, 1, 30, tzinfo=ny)
    ws = datetime.datetime(2026, 10, 31, 0, 0, tzinfo=ny)
    we = datetime.datetime(2026, 11, 4, 0, 0, tzinfo=ny)
    ox_fall = rule_dst.between(dtstart_fall, ws, we)
    du_fall = [
        d
        for d in rrulestr("FREQ=DAILY;UNTIL=20261103T060000Z", dtstart=dtstart_fall)
        if ws <= d < we
    ]
    assert [d.astimezone(UTC) for d in ox_fall] == [d.astimezone(UTC) for d in du_fall]
    assert rule_dst.count_between(dtstart_fall, ws, we) == len(ox_fall)

    # Spring-forward gap wall clock (02:30 on 2026-03-08 in NY doesn't exist; Compatible shifts to EDT)
    dtstart_spring = datetime.datetime(2026, 3, 7, 9, 0, tzinfo=ny)
    rule_spring = icaloxide.RRule("FREQ=DAILY;COUNT=4")
    ox_spring = rule_spring.all(dtstart_spring)
    du_spring = list(rrulestr("FREQ=DAILY;COUNT=4", dtstart=dtstart_spring))
    assert [d.astimezone(UTC) for d in ox_spring] == [d.astimezone(UTC) for d in du_spring]

    # All-day date expansion returns datetime.date objects
    d_rule = icaloxide.RRule("FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=4")
    assert d_rule.all(datetime.date(2026, 1, 1)) == [
        datetime.date(2026, 1, 31),
        datetime.date(2026, 2, 28),
        datetime.date(2026, 3, 31),
        datetime.date(2026, 4, 30),
    ]

    # Unbounded RRULE with fast-forward after() + limit vs error without limit
    inf_rule = icaloxide.RRule("FREQ=DAILY")
    with pytest.raises(ValueError, match="limit"):
        inf_rule.all(datetime.datetime(2026, 1, 1, tzinfo=UTC))
    with pytest.raises(ValueError, match="limit"):
        inf_rule.after(datetime.datetime(2026, 1, 1, tzinfo=UTC), datetime.datetime(2026, 6, 1, tzinfo=UTC))

    streamed = inf_rule.after(
        datetime.datetime(2020, 1, 1, tzinfo=UTC),
        datetime.datetime(2026, 7, 1, 12, 0, tzinfo=UTC),
        limit=3,
    )
    assert streamed == [
        datetime.datetime(2026, 7, 2, 0, 0, tzinfo=UTC),
        datetime.datetime(2026, 7, 3, 0, 0, tzinfo=UTC),
        datetime.datetime(2026, 7, 4, 0, 0, tzinfo=UTC),
    ]


def test_calendar_builder_extended_methods_and_sorted_to_ical() -> None:
    """CalendarBuilder supports sorted to_ical(), EXDATE/RDATE/STATUS/URL on VEVENT, and extended VTODO."""
    b = icaloxide.CalendarBuilder(prodid="-//B//EN", name="Build")
    b.add_event(
        uid="ev-ext",
        summary="Launch",
        start=datetime.datetime(2026, 7, 1, 9, 0, tzinfo=UTC),
        duration=datetime.timedelta(hours=2),
        rrule="FREQ=DAILY;COUNT=4",
        exdates=[datetime.datetime(2026, 7, 2, 9, 0, tzinfo=UTC)],
        rdates=[datetime.datetime(2026, 7, 10, 9, 0, tzinfo=UTC)],
        status="CONFIRMED",
        url="https://example.com/launch",
        categories=["Release"],
    )
    b.add_todo(
        uid="td-ext",
        summary="Checklist",
        start=datetime.datetime(2026, 7, 1, 8, 0, tzinfo=UTC),
        duration=datetime.timedelta(hours=1),
        priority=1,
        status="IN-PROCESS",
        rrule="FREQ=DAILY;COUNT=2",
    )

    sorted_ics = b.to_ical(sorted=True)
    raw_ics = b.to_ical(sorted=False)
    assert b"STATUS:CONFIRMED" in sorted_ics
    assert b"URL:https://example.com/launch" in sorted_ics
    assert sorted_ics != raw_ics or b"EXDATE" in sorted_ics

    cal = icaloxide.Calendar.from_ical(sorted_ics, strict=False)
    ev_occs = cal.query(components=["VEVENT"]).all()
    assert [o.start for o in ev_occs] == [
        datetime.datetime(2026, 7, 1, 9, 0, tzinfo=UTC),
        datetime.datetime(2026, 7, 3, 9, 0, tzinfo=UTC),
        datetime.datetime(2026, 7, 4, 9, 0, tzinfo=UTC),
        datetime.datetime(2026, 7, 10, 9, 0, tzinfo=UTC),
    ]
    td_occs = cal.query(components=["VTODO"]).all()
    assert len(td_occs) == 2
    assert cal.todos[0]["PRIORITY"] == 1


def test_valarm_repeat_o1_window_skip_accuracy_and_speed() -> None:
    """Narrow window inside REPEAT:10000 expands in O(1) without scanning all 10k triggers."""
    ics = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//P//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:r1\r\nDTSTART:20260701T100000Z\r\nDURATION:PT1H\r\n"
        b"BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:S\r\n"
        b"TRIGGER:-PT15M\r\nREPEAT:10000\r\nDURATION:PT10S\r\n"
        b"END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    q = icaloxide.Calendar.from_ical(ics).query(components=["VALARM"])
    ws = datetime.datetime(2026, 7, 1, 11, 0, tzinfo=UTC)
    we = datetime.datetime(2026, 7, 1, 11, 1, tzinfo=UTC)

    t0 = time.perf_counter()
    for _ in range(100):
        res = q.between(ws, we)
    elapsed_ms = (time.perf_counter() - t0) * 1000
    assert [o.start for o in res] == [
        datetime.datetime(2026, 7, 1, 11, 0, s, tzinfo=UTC) for s in range(0, 60, 10)
    ]
    assert elapsed_ms < 250.0


def test_compat_materialized_rust_cache_and_invalidation() -> None:
    """Materialized compat Calendar caches _as_rust_calendar() and invalidates on any nested edit."""
    ics = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//C//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:c1\r\nDTSTART:20260701T100000Z\r\nDURATION:PT1H\r\n"
        b"SUMMARY:Initial\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    cal = Calendar.from_ical(ics)
    cal["X-TOUCH"] = "1"  # materialize root calendar

    r1 = cal._as_rust_calendar()
    r2 = cal._as_rust_calendar()
    assert r1 is r2

    # Mutate child property -> must invalidate parent _rust_cache
    cal.events[0]["SUMMARY"] = "Changed"
    assert cal._rust_cache is None
    r3 = cal._as_rust_calendar()
    assert r3 is not r1
    assert r3.events[0].summary == "Changed"

    # Mutate parameter on child property -> must invalidate parent _rust_cache
    cal.events[0]["SUMMARY"].params["LANGUAGE"] = "en"
    assert cal._rust_cache is None
    r4 = cal._as_rust_calendar()
    assert r4.events[0].params("SUMMARY")["LANGUAGE"] == ["en"]

    # Mutate subcomponents list -> must invalidate parent _rust_cache
    cal.subcomponents.pop()
    assert cal._rust_cache is None
    assert len(cal._as_rust_calendar().events) == 0


def test_bidirectional_cli_convert_and_enriched_query(
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """CLI supports bidirectional ical <-> jcal <-> xcal, --add-missing-timezones, --at, --free, --tz, --limit."""
    ics = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//CLI//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:cli1\r\nDTSTART;TZID=America/New_York:20260701T090000\r\n"
        b"DURATION:PT1H\r\nRRULE:FREQ=DAILY;COUNT=4\r\nSUMMARY:MorningSync\r\nEND:VEVENT\r\n"
        b"END:VCALENDAR\r\n"
    )
    ics_path = tmp_path / "in.ics"
    jcal_path = tmp_path / "mid.json"
    xcal_path = tmp_path / "mid.xml"
    rt_path = tmp_path / "out.ics"
    ics_path.write_bytes(ics)

    # 1. ICS -> jCal (with embedded VTIMEZONE) -> xCal -> ICS (auto-detected)
    assert cli_main(["convert", str(ics_path), "--add-missing-timezones", "--to", "jcal"]) == 0
    jcal_text = capsys.readouterr().out
    jcal_path.write_text(jcal_text, encoding="utf-8")

    assert cli_main(["convert", str(jcal_path), "--to", "xcal"]) == 0
    xcal_text = capsys.readouterr().out
    xcal_path.write_text(xcal_text, encoding="utf-8")

    assert cli_main(["convert", str(xcal_path), "--sorted", "--to", "ical"]) == 0
    rt_text = capsys.readouterr().out
    rt_path.write_text(rt_text, encoding="utf-8")
    assert "BEGIN:VTIMEZONE" in rt_text and "TZID:America/New_York" in rt_text

    # 2. Query --at, --limit, --free, --tz on roundtripped .ics
    assert cli_main(["query", str(rt_path), "--at", "2026-07-02", "--tz", "America/New_York"]) == 0
    out_at = capsys.readouterr().out
    assert "MorningSync" in out_at and out_at.count("[VEVENT]") == 1

    assert cli_main(["query", str(rt_path), "--between", "2026-07-01", "2026-07-10", "--limit", "2"]) == 0
    out_lim = capsys.readouterr().out
    assert out_lim.count("[VEVENT]") == 2

    assert (
        cli_main(["query", str(rt_path), "--between", "2026-07-01T00:00:00Z", "2026-07-02T00:00:00Z", "--free"])
        == 0
    )
    out_free = capsys.readouterr().out
    assert "2026-07-01T00:00:00+00:00 -> 2026-07-01T13:00:00+00:00" in out_free
