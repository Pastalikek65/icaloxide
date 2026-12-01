"""v0.9.6 Round-7 independent audit regression tests: UTF-8 BYDAY safety, VALARM REPEAT DoS cap, pickle, concurrency."""

from __future__ import annotations

import concurrent.futures
import datetime
import pickle
import random

import icaloxide
import pytest
from icaloxide.compat.icalendar import Calendar, Parameters, vRecur
from icaloxide.compat.recurring_ical_events import of as compat_of

UTC = datetime.timezone.utc


def test_non_ascii_utf8_byday_never_panics_in_rrule_or_vtimezone() -> None:
    """Multi-byte UTF-8 BYDAY tokens return clean ValueError / skip rather than panicking."""
    for token in ("ö", "1ö", "🚀", "\ufffd", "🚀MO"):
        ics = (
            f"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//U//EN\r\n"
            f"BEGIN:VEVENT\r\nUID:u8\r\nDTSTART:20260701T100000Z\r\n"
            f"RRULE:FREQ=WEEKLY;BYDAY={token}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        ).encode("utf-8")
        cal = icaloxide.Calendar.from_ical(ics)
        ws, we = datetime.datetime(2026, 1, 1, tzinfo=UTC), datetime.datetime(2026, 12, 31, tzinfo=UTC)
        with pytest.raises(ValueError):
            cal.query().between(ws, we)
        skipped = cal.query(skip_bad_series=True)
        assert skipped.between(ws, we) == []
        assert len(skipped.suppressed_errors) == 1

    # Also test inside VTIMEZONE RRULE
    vtz_ics = (
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//U//EN\r\n"
        "BEGIN:VTIMEZONE\r\nTZID:Custom/U8\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\n"
        "TZOFFSETFROM:+0100\r\nTZOFFSETTO:+0000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=1ö\r\n"
        "END:STANDARD\r\nEND:VTIMEZONE\r\n"
        "BEGIN:VEVENT\r\nUID:v8\r\nDTSTART;TZID=Custom/U8:20260701T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    ).encode("utf-8")
    cal_v = icaloxide.Calendar.from_ical(vtz_ics)
    assert len(cal_v.query().between(datetime.datetime(2026, 1, 1, tzinfo=UTC), datetime.datetime(2026, 12, 31, tzinfo=UTC))) == 1


def test_500_case_binary_mutation_fuzz_never_panics() -> None:
    """500 mutated binary/UTF-8 payloads never panic across parse, serialize, or skip_bad_series query."""
    rng = random.Random(999888)
    seeds = [
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//F//EN\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART;TZID=America/New_York:20260701T090000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;COUNT=3\r\nSUMMARY;CN=\"O^'Brien\":Hi\\, there\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        b"BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:X\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0000\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nEND:VCALENDAR\r\n",
    ]
    ws, we = datetime.datetime(2026, 1, 1, tzinfo=UTC), datetime.datetime(2026, 12, 31, tzinfo=UTC)

    for _ in range(500):
        buf = bytearray(rng.choice(seeds))
        for _ in range(rng.randint(1, 12)):
            op = rng.randint(0, 3)
            pos = rng.randint(0, max(0, len(buf) - 1)) if buf else 0
            if op == 0 and buf:
                buf[pos] = rng.choice([0, 10, 13, 32, 34, 58, 59, 92, 94, 128, 255, rng.randint(0, 255)])
            elif op == 1:
                buf[pos:pos] = bytes([rng.randint(0, 255) for _ in range(rng.randint(1, 8))])
            elif op == 2 and buf:
                del buf[pos : pos + rng.randint(1, 10)]
            else:
                buf = buf[:pos]
        raw = bytes(buf)
        try:
            c = icaloxide.Calendar.from_ical(raw, strict=False)
            _ = c.to_ical()
            _ = c.query(skip_bad_series=True).between(ws, we)
        except ValueError:
            pass
        try:
            _ = icaloxide.Calendar.from_ical(raw, strict=True)
        except ValueError:
            pass


def test_valarm_repeat_dos_cap_rust_and_python() -> None:
    """VALARM REPEAT values are bounded to 10,000 repeats in both Rust query and compat Alarms."""
    ics_rel = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//DOS//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:rep-rel\r\nDTSTART:20260701T100000Z\r\nDURATION:PT1H\r\n"
        b"BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Flood\r\n"
        b"TRIGGER:-PT15M\r\nREPEAT:10000000\r\nDURATION:PT1S\r\n"
        b"END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    ws = datetime.datetime(2026, 7, 1, tzinfo=UTC)
    we = datetime.datetime(2026, 7, 31, tzinfo=UTC)
    occs_rel = icaloxide.Calendar.from_ical(ics_rel).query(components=["VALARM"]).between(ws, we)
    assert len(occs_rel) == 10_001

    compat_times = Calendar.from_ical(ics_rel).events[0].alarms.times
    assert len(compat_times) == 10_001

    ics_abs = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//DOS//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:rep-abs\r\nDTSTART:20260701T100000Z\r\nDURATION:PT1H\r\n"
        b"BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:AbsFlood\r\n"
        b"TRIGGER;VALUE=DATE-TIME:20260701T094500Z\r\nREPEAT:10000000\r\nDURATION:PT1S\r\n"
        b"END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    occs_abs = icaloxide.Calendar.from_ical(ics_abs).query(components=["VALARM"]).between(ws, we)
    assert len(occs_abs) == 10_001


def test_vrecur_and_parameters_pickle_roundtrip_and_multithread_stress() -> None:
    """Parameters and vRecur support pickle cleanly; multi-threaded parsing/querying stays safe."""
    pm = Parameters({"CN": "Alice", "MEMBER": ["mailto:a@b.com", "mailto:c@d.com"]})
    pm.quote_also = ["CN"]
    pm_un = pickle.loads(pickle.dumps(pm))
    assert pm_un == pm
    assert pm_un.quote_also == ["CN"]
    pm_un["ROLE"] = "REQ-PARTICIPANT"

    vr = vRecur.from_ical("FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20261231T235959Z", params={"X-P": "1"})
    vr_un = pickle.loads(pickle.dumps(vr))
    assert vr_un == vr
    assert vr_un.params == vr.params
    vr_un["COUNT"] = 3

    # Bound vRecur pickled from a materialized Event
    ics = (
        b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//MT//EN\r\n"
        b"BEGIN:VEVENT\r\nUID:mt1\r\nDTSTART;TZID=America/New_York:20260306T090000\r\n"
        b"DURATION:PT1H\r\nRRULE:FREQ=DAILY;COUNT=10\r\nSUMMARY:ThreadTest\r\nEND:VEVENT\r\n"
        b"END:VCALENDAR\r\n"
    )
    ev = Calendar.from_ical(ics).events[0]
    assert pickle.loads(pickle.dumps(ev["RRULE"])) == ev["RRULE"]

    shared_cal = icaloxide.Calendar.from_ical(ics)
    ws, we = datetime.datetime(2026, 3, 1, tzinfo=UTC), datetime.datetime(2026, 4, 1, tzinfo=UTC)

    def _worker(_idx: int) -> int:
        for _ in range(15):
            c = icaloxide.Calendar.from_ical(ics)
            assert len(c.query().between(ws, we)) == 10
            assert len(shared_cal.query().between(ws, we)) == 10
            assert len(compat_of(Calendar.from_ical(ics)).between(ws, we)) == 10
        return 15

    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        assert sum(pool.map(_worker, range(8))) == 120
