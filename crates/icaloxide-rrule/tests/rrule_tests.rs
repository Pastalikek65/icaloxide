use std::sync::Arc;

use icaloxide_core::datetime::{CalDate, CalDateTime, CalTime};
use icaloxide_core::error::ParseOptions;
use icaloxide_core::{Calendar, ComponentKind};
use icaloxide_rrule::{
    expand_rrule, CalendarQuery, IterationBudget, LocalDateTime, QueryOptions, RRule, RRuleError,
};
use smallvec::smallvec;

fn ldt(y: i16, m: u8, d: u8, hh: u8, mm: u8, ss: u8) -> LocalDateTime {
    LocalDateTime::new(
        CalDate::new(y, m, d).unwrap(),
        CalTime::new(hh, mm, ss).unwrap(),
    )
}

fn utc_ts(y: i16, m: u8, d: u8, hh: u8, mm: u8, ss: u8) -> i64 {
    ldt(y, m, d, hh, mm, ss).to_naive_timestamp()
}

#[test]
fn yearly_monthly_and_bysetpos_workday() {
    // Last weekday of each month in Q1 2026
    let rule = RRule::parse("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=4").unwrap();
    let res = expand_rrule(
        &rule,
        ldt(2026, 1, 1, 9, 0, 0),
        None,
        None,
        None,
        IterationBudget::default(),
    )
    .unwrap();
    assert_eq!(
        res,
        vec![
            ldt(2026, 1, 30, 9, 0, 0), // Jan 31 is Saturday -> Fri Jan 30
            ldt(2026, 2, 27, 9, 0, 0), // Feb 28 is Saturday -> Fri Feb 27
            ldt(2026, 3, 31, 9, 0, 0), // Mar 31 is Tuesday
            ldt(2026, 4, 30, 9, 0, 0), // Apr 30 is Thursday
        ]
    );

    // YEARLY + BYWEEKNO + BYDAY
    let wk_rule = RRule::parse("FREQ=YEARLY;BYWEEKNO=1;BYDAY=MO;COUNT=2;WKST=MO").unwrap();
    let wk_res = expand_rrule(
        &wk_rule,
        ldt(2026, 1, 1, 8, 0, 0),
        None,
        None,
        None,
        IterationBudget::default(),
    )
    .unwrap();
    assert_eq!(wk_res.len(), 2);
    assert_eq!(wk_res[0].date, CalDate::new(2027, 1, 4).unwrap());

    // YEARLY + BYYEARDAY=-1
    let yd_rule = RRule::parse("FREQ=YEARLY;BYYEARDAY=-1;COUNT=2").unwrap();
    let yd_res = expand_rrule(
        &yd_rule,
        ldt(2024, 1, 1, 12, 0, 0),
        None,
        None,
        None,
        IterationBudget::default(),
    )
    .unwrap();
    assert_eq!(
        yd_res,
        vec![ldt(2024, 12, 31, 12, 0, 0), ldt(2025, 12, 31, 12, 0, 0)]
    );
}

#[test]
fn weekly_daily_and_subdaily_frequencies() {
    let weekly_rule = RRule::parse("FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=SU,WE;COUNT=4").unwrap();
    let weekly_res = expand_rrule(
        &weekly_rule,
        ldt(2026, 11, 25, 10, 0, 0), // Wednesday
        None,
        None,
        None,
        IterationBudget::default(),
    )
    .unwrap();
    assert_eq!(
        weekly_res,
        vec![
            ldt(2026, 11, 25, 10, 0, 0), // Wed
            ldt(2026, 12, 6, 10, 0, 0),  // Sun (2 weeks from Sun Nov 22)
            ldt(2026, 12, 9, 10, 0, 0),  // Wed
            ldt(2026, 12, 20, 10, 0, 0), // Sun
        ]
    );

    let daily_rule = RRule::parse("FREQ=DAILY;INTERVAL=3;COUNT=2").unwrap();
    assert_eq!(
        expand_rrule(
            &daily_rule,
            ldt(2026, 1, 30, 9, 0, 0),
            None,
            None,
            None,
            IterationBudget::default(),
        )
        .unwrap(),
        vec![ldt(2026, 1, 30, 9, 0, 0), ldt(2026, 2, 2, 9, 0, 0)]
    );

    let hourly_rule = RRule::parse("FREQ=HOURLY;INTERVAL=3;COUNT=3").unwrap();
    assert_eq!(
        expand_rrule(
            &hourly_rule,
            ldt(2026, 1, 1, 22, 0, 0),
            None,
            None,
            None,
            IterationBudget::default(),
        )
        .unwrap(),
        vec![
            ldt(2026, 1, 1, 22, 0, 0),
            ldt(2026, 1, 2, 1, 0, 0),
            ldt(2026, 1, 2, 4, 0, 0),
        ]
    );

    let minutely_rule = RRule::parse("FREQ=MINUTELY;INTERVAL=45;COUNT=2").unwrap();
    assert_eq!(
        expand_rrule(
            &minutely_rule,
            ldt(2026, 1, 1, 0, 30, 0),
            None,
            None,
            None,
            IterationBudget::default(),
        )
        .unwrap(),
        vec![ldt(2026, 1, 1, 0, 30, 0), ldt(2026, 1, 1, 1, 15, 0)]
    );

    let secondly_rule = RRule::parse("FREQ=SECONDLY;INTERVAL=30;COUNT=3").unwrap();
    assert_eq!(
        expand_rrule(
            &secondly_rule,
            ldt(2026, 1, 1, 0, 0, 15),
            None,
            None,
            None,
            IterationBudget::default(),
        )
        .unwrap(),
        vec![
            ldt(2026, 1, 1, 0, 0, 15),
            ldt(2026, 1, 1, 0, 0, 45),
            ldt(2026, 1, 1, 0, 1, 15),
        ]
    );
}

#[test]
fn fast_forward_56_years_and_dos_budget_guard() {
    // 1970 -> 2026 weekly fast-forward should check only ~2 periods, not 2,900+
    let rule = RRule::parse("FREQ=WEEKLY;BYDAY=MO,FR").unwrap();
    let tight_budget = IterationBudget {
        max_periods: 20,
        max_empty_periods: 5,
    };
    let res = expand_rrule(
        &rule,
        ldt(1970, 1, 2, 9, 0, 0),
        None,
        Some(ldt(2026, 6, 1, 0, 0, 0)),
        Some(ldt(2026, 6, 8, 0, 0, 0)),
        tight_budget,
    )
    .unwrap();
    assert_eq!(
        res,
        vec![ldt(2026, 6, 1, 9, 0, 0), ldt(2026, 6, 5, 9, 0, 0)]
    );

    // Impossible Feb 30 rule must terminate with BudgetExceeded
    let impossible = RRule::parse("FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30").unwrap();
    let err = expand_rrule(
        &impossible,
        ldt(2026, 1, 1, 0, 0, 0),
        None,
        None,
        None,
        IterationBudget {
            max_periods: 10_000,
            max_empty_periods: 500,
        },
    )
    .unwrap_err();
    assert_eq!(err, RRuleError::BudgetExceeded);
}

#[test]
fn dst_wall_clock_exdate_recurrence_id_and_thisandfuture() {
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//rrule-test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:standup@icaloxide\r\n\
DTSTART;TZID=America/New_York:20260306T090000\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=DAILY;COUNT=6\r\n\
EXDATE;TZID=America/New_York:20260307T090000\r\n\
EXDATE:20260310T130000Z\r\n\
SUMMARY:Standup\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:standup@icaloxide\r\n\
RECURRENCE-ID;TZID=America/New_York:20260309T090000\r\n\
DTSTART;TZID=America/New_York:20260309T110000\r\n\
DURATION:PT45M\r\n\
SUMMARY:Standup (Moved)\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:weekly-shift@icaloxide\r\n\
DTSTART:20260101T100000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=WEEKLY;COUNT=4\r\n\
SUMMARY:Old Time\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:weekly-shift@icaloxide\r\n\
RECURRENCE-ID;RANGE=THISANDFUTURE:20260115T100000Z\r\n\
DTSTART:20260115T140000Z\r\n\
DURATION:PT1H\r\n\
SUMMARY:New Time\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal =
        Arc::new(Calendar::parse_with_options(ics.as_bytes(), &ParseOptions::strict()).unwrap());
    let query = CalendarQuery::new(Arc::clone(&cal), QueryOptions::default()).unwrap();

    // Standup checks across 2026-03-08 DST spring forward in America/New_York (EST -05:00 -> EDT -04:00)
    let occs = query
        .between(utc_ts(2026, 3, 6, 0, 0, 0), utc_ts(2026, 3, 12, 23, 59, 59))
        .unwrap();
    // Master dates: Mar 6 (EST 14:00Z), Mar 7 (EXDATE), Mar 8 (EDT 13:00Z!), Mar 9 (Moved to 11:00 EDT = 15:00Z), Mar 10 (EXDATE 13:00Z), Mar 11 (EDT 13:00Z)
    assert_eq!(occs.len(), 4);
    assert_eq!(occs[0].start_utc, utc_ts(2026, 3, 6, 14, 0, 0));
    assert_eq!(occs[1].start_utc, utc_ts(2026, 3, 8, 13, 0, 0)); // wall clock stayed 09:00 across DST!
    assert_eq!(occs[2].start_utc, utc_ts(2026, 3, 9, 15, 0, 0)); // moved override
    assert_eq!(
        cal.component(occs[2].component_id).unwrap().summary(),
        Some("Standup (Moved)")
    );
    assert_eq!(occs[3].start_utc, utc_ts(2026, 3, 11, 13, 0, 0));

    // THISANDFUTURE check: Jan 1 & Jan 8 at 10:00Z from master; Jan 15 & Jan 22 shifted to 14:00Z with "New Time"
    let tf_occs = query
        .between(utc_ts(2026, 1, 1, 0, 0, 0), utc_ts(2026, 1, 31, 0, 0, 0))
        .unwrap();
    assert_eq!(tf_occs.len(), 4);
    assert_eq!(tf_occs[0].start_utc, utc_ts(2026, 1, 1, 10, 0, 0));
    assert_eq!(tf_occs[1].start_utc, utc_ts(2026, 1, 8, 10, 0, 0));
    assert_eq!(tf_occs[2].start_utc, utc_ts(2026, 1, 15, 14, 0, 0));
    assert_eq!(tf_occs[3].start_utc, utc_ts(2026, 1, 22, 14, 0, 0));
    assert_eq!(
        cal.component(tf_occs[3].component_id).unwrap().summary(),
        Some("New Time")
    );
}

#[test]
fn vtodo_vfreebusy_valarm_and_streaming_after() {
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//multi-comp//EN\r\n\
BEGIN:VEVENT\r\n\
UID:inf-a\r\n\
DTSTART:20260101T100000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=DAILY\r\n\
SUMMARY:Daily A\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
TRIGGER:-PT15M\r\n\
REPEAT:1\r\n\
DURATION:PT5M\r\n\
DESCRIPTION:Soon\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:inf-b\r\n\
DTSTART:20260101T080000Z\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=DAILY;INTERVAL=2\r\n\
SUMMARY:Every 2d B\r\n\
END:VEVENT\r\n\
BEGIN:VTODO\r\n\
UID:todo-1\r\n\
DUE:20260102T170000Z\r\n\
SUMMARY:Submit Report\r\n\
END:VTODO\r\n\
BEGIN:VFREEBUSY\r\n\
UID:fb-1\r\n\
FREEBUSY:20260102T120000Z/PT2H\r\n\
END:VFREEBUSY\r\n\
END:VCALENDAR\r\n";

    let cal =
        Arc::new(Calendar::parse_with_options(ics.as_bytes(), &ParseOptions::strict()).unwrap());

    // Streaming after() over two infinite VEVENTs
    let ev_query = Arc::new(CalendarQuery::new(Arc::clone(&cal), QueryOptions::default()).unwrap());
    let first_five: Vec<_> = ev_query
        .after(utc_ts(2026, 1, 1, 0, 0, 0))
        .take(5)
        .map(Result::unwrap)
        .collect();
    let starts: Vec<CalDateTime> = first_five.iter().map(|o| o.start_local.clone()).collect();
    assert_eq!(
        starts,
        vec![
            CalDateTime::parse_bytes(b"20260101T080000Z", None).unwrap(), // B day 1
            CalDateTime::parse_bytes(b"20260101T100000Z", None).unwrap(), // A day 1
            CalDateTime::parse_bytes(b"20260102T100000Z", None).unwrap(), // A day 2
            CalDateTime::parse_bytes(b"20260103T080000Z", None).unwrap(), // B day 3
            CalDateTime::parse_bytes(b"20260103T100000Z", None).unwrap(), // A day 3
        ]
    );

    // VALARM + VTODO + VFREEBUSY query
    let multi_opts = QueryOptions {
        components: smallvec![
            ComponentKind::VTodo,
            ComponentKind::VFreeBusy,
            ComponentKind::VAlarm
        ],
        ..QueryOptions::default()
    };
    let multi_q = CalendarQuery::new(Arc::clone(&cal), multi_opts).unwrap();
    let multi_occs = multi_q
        .between(utc_ts(2026, 1, 2, 0, 0, 0), utc_ts(2026, 1, 2, 23, 59, 59))
        .unwrap();
    // Expect: 2 VALARMs (09:45Z and 09:50Z), 1 VFREEBUSY (12:00Z..14:00Z), 1 VTODO (17:00Z)
    assert_eq!(multi_occs.len(), 4);
    assert_eq!(multi_occs[0].kind, ComponentKind::VAlarm);
    assert_eq!(multi_occs[0].start_utc, utc_ts(2026, 1, 2, 9, 45, 0));
    assert_eq!(multi_occs[1].kind, ComponentKind::VAlarm);
    assert_eq!(multi_occs[1].start_utc, utc_ts(2026, 1, 2, 9, 50, 0));
    assert_eq!(multi_occs[2].kind, ComponentKind::VFreeBusy);
    assert_eq!(multi_occs[3].kind, ComponentKind::VTodo);
}

#[test]
fn rdate_period_thisandfuture_split_skip_bad_and_valarm_after() {
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//v02-test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:rdate-per\r\n\
DTSTART:20260101T100000Z\r\n\
DURATION:PT1H\r\n\
RDATE;VALUE=PERIOD:20260105T120000Z/PT3H\r\n\
SUMMARY:With Period RDATE\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
TRIGGER:-PT30M\r\n\
DESCRIPTION:Alarm\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:split-tf\r\n\
DTSTART:20260201T090000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=WEEKLY;COUNT=4\r\n\
SUMMARY:Phase A\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:split-tf\r\n\
RECURRENCE-ID;RANGE=THISANDFUTURE:20260215T090000Z\r\n\
DTSTART:20260215T140000Z\r\n\
DURATION:PT2H\r\n\
SUMMARY:Phase B Shifted\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:bad-series\r\n\
DTSTART:20260101T000000Z\r\n\
RRULE:FREQ=INVALID_FREQ\r\n\
SUMMARY:Broken\r\n\
END:VEVENT\r\n\
BEGIN:VAVAILABILITY\r\n\
UID:avail-container\r\n\
BEGIN:AVAILABLE\r\n\
UID:avail-win\r\n\
DTSTART:20260110T090000Z\r\n\
DTEND:20260110T170000Z\r\n\
RRULE:FREQ=DAILY;COUNT=2\r\n\
SUMMARY:Office Hours\r\n\
END:AVAILABLE\r\n\
END:VAVAILABILITY\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let opts = QueryOptions {
        components: smallvec![ComponentKind::VEvent, ComponentKind::Available],
        skip_bad_series: true,
        ..QueryOptions::default()
    };
    let q = Arc::new(CalendarQuery::new(Arc::clone(&cal), opts).unwrap());
    assert_eq!(q.suppressed_errors().len(), 1);

    // Period RDATE preserves 3-hour custom span
    let jan = q
        .between(utc_ts(2026, 1, 1, 0, 0, 0), utc_ts(2026, 1, 15, 0, 0, 0))
        .unwrap();
    assert_eq!(jan.len(), 4); // Jan 1 (1h), Jan 5 (3h), Jan 10 (8h), Jan 11 (8h)
    assert_eq!(jan[1].end_utc - jan[1].start_utc, 3 * 3600);
    assert_eq!(jan[2].kind, ComponentKind::Available);

    // THISANDFUTURE shifted Feb 15 & Feb 22 to 14:00Z (2h) while keeping Feb 1 & Feb 8 at 09:00Z (1h)
    let feb = q
        .between(utc_ts(2026, 2, 1, 0, 0, 0), utc_ts(2026, 2, 28, 0, 0, 0))
        .unwrap();
    assert_eq!(feb.len(), 4);
    assert_eq!(feb[0].start_utc, utc_ts(2026, 2, 1, 9, 0, 0));
    assert_eq!(feb[1].start_utc, utc_ts(2026, 2, 8, 9, 0, 0));
    assert_eq!(feb[2].start_utc, utc_ts(2026, 2, 15, 14, 0, 0));
    assert_eq!(feb[2].end_utc - feb[2].start_utc, 2 * 3600);
    assert_eq!(feb[3].start_utc, utc_ts(2026, 2, 22, 14, 0, 0));

    // VALARM streaming after()
    let alarm_opts = QueryOptions {
        components: smallvec![ComponentKind::VAlarm],
        skip_bad_series: true,
        ..QueryOptions::default()
    };
    let alarm_q = Arc::new(CalendarQuery::new(Arc::clone(&cal), alarm_opts).unwrap());
    let alarms: Vec<_> = alarm_q
        .after(utc_ts(2026, 1, 1, 0, 0, 0))
        .map(Result::unwrap)
        .collect();
    assert_eq!(alarms.len(), 2);
    assert_eq!(alarms[0].start_utc, utc_ts(2026, 1, 1, 9, 30, 0));
    assert_eq!(alarms[1].start_utc, utc_ts(2026, 1, 5, 11, 30, 0));
}

#[test]
fn upstream_rrule_bug_regressions_and_busy_free_intervals() {
    // #306: UTC EXDATE (2026-01-02T09:00:00Z) must NOT suppress a zoned 09:00 America/New_York (= 14:00Z) occurrence
    // #2193: DURATION:P1D preserves wall-clock 09:00 across DST spring-forward, while PT24H adds exact 24 hours
    // #310: lowercase RANGE=thisandfuture works
    // #234: VALARM on all-day DATE event triggers cleanly
    // #188: VTODO without DTSTART or DUE is skipped without error
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//v03-rrule//EN\r\n\
BEGIN:VEVENT\r\n\
UID:dst-ny\r\n\
DTSTART;TZID=America/New_York:20260308T010000\r\n\
DURATION:P1D\r\n\
SUMMARY:Nominal Day\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:exact-24h\r\n\
DTSTART;TZID=America/New_York:20260308T010000\r\n\
DURATION:PT24H\r\n\
TRANSP:TRANSPARENT\r\n\
SUMMARY:Exact 24h Transparent\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:ex-306\r\n\
DTSTART;TZID=America/New_York:20260101T090000\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=DAILY;COUNT=2\r\n\
EXDATE:20260102T090000Z\r\n\
SUMMARY:No Collision\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:all-day-alarm\r\n\
DTSTART;VALUE=DATE:20260401\r\n\
DURATION:P2D\r\n\
SUMMARY:Vacation\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
TRIGGER;RELATED=start:-PT30M\r\n\
DESCRIPTION:Pack\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VTODO\r\n\
UID:todo-no-time\r\n\
SUMMARY:Someday\r\n\
END:VTODO\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let q = Arc::new(
        CalendarQuery::new(
            Arc::clone(&cal),
            QueryOptions {
                components: smallvec![ComponentKind::VEvent, ComponentKind::VTodo],
                ..QueryOptions::default()
            },
        )
        .unwrap(),
    );

    // #2193: Mar 8 01:00 EST = 06:00Z. P1D -> Mar 9 01:00 EDT = 05:00Z (23h elapsed); PT24H -> Mar 9 02:00 EDT = 06:00Z (24h elapsed)
    let dst_occs = q
        .between(utc_ts(2026, 3, 8, 0, 0, 0), utc_ts(2026, 3, 10, 0, 0, 0))
        .unwrap();
    assert_eq!(dst_occs.len(), 2);
    assert_eq!(dst_occs[0].end_utc - dst_occs[0].start_utc, 23 * 3600);
    assert_eq!(dst_occs[1].end_utc - dst_occs[1].start_utc, 24 * 3600);

    // Busy intervals ignore TRANSP:TRANSPARENT (exact-24h), leaving only 23h Nominal Day
    let busy = q
        .busy_intervals(utc_ts(2026, 3, 8, 0, 0, 0), utc_ts(2026, 3, 10, 0, 0, 0))
        .unwrap();
    assert_eq!(busy.len(), 1);
    assert_eq!(busy[0].end_utc - busy[0].start_utc, 23 * 3600);
    let free = q
        .free_intervals(utc_ts(2026, 3, 8, 0, 0, 0), utc_ts(2026, 3, 10, 0, 0, 0))
        .unwrap();
    assert_eq!(free.len(), 2);

    // #306: both Jan 1 & Jan 2 at 09:00 NY (14:00Z) must survive because 09:00Z != 14:00Z
    let jan = q
        .between(utc_ts(2026, 1, 1, 0, 0, 0), utc_ts(2026, 1, 5, 0, 0, 0))
        .unwrap();
    assert_eq!(jan.len(), 2);

    // count_all & next_after
    assert_eq!(q.count_all().unwrap(), 5);
    let nxt = q.next_after(utc_ts(2026, 1, 2, 0, 0, 0)).unwrap().unwrap();
    assert_eq!(nxt.start_utc, utc_ts(2026, 1, 2, 14, 0, 0));

    // #234 & #2197: VALARM on all-day DATE event triggers at 2026-03-31 23:30Z
    let aq = Arc::new(
        CalendarQuery::new(
            Arc::clone(&cal),
            QueryOptions {
                components: smallvec![ComponentKind::VAlarm],
                ..QueryOptions::default()
            },
        )
        .unwrap(),
    );
    let al = aq
        .between(utc_ts(2026, 3, 30, 0, 0, 0), utc_ts(2026, 4, 2, 0, 0, 0))
        .unwrap();
    assert_eq!(al.len(), 1);
    assert_eq!(al[0].start_utc, utc_ts(2026, 3, 31, 23, 30, 0));
}

#[test]
fn byweekno_cross_year_iso_spill_parity() {
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//v031-byweekno//EN\r\n\
BEGIN:VEVENT\r\n\
UID:w1-mo\r\n\
DTSTART:20250101T090000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=YEARLY;BYWEEKNO=1;BYDAY=MO;COUNT=5\r\n\
SUMMARY:Week1Mon\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:wlast-su\r\n\
DTSTART:20251228T090000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=YEARLY;BYWEEKNO=-1;BYDAY=SU;COUNT=4\r\n\
SUMMARY:LastWeekSun\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:w1-su-wkst\r\n\
DTSTART:20250101T090000Z\r\n\
DURATION:PT1H\r\n\
RRULE:FREQ=YEARLY;BYWEEKNO=1;WKST=SU;BYDAY=SU;COUNT=4\r\n\
SUMMARY:Week1SunWkstSu\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let q = Arc::new(CalendarQuery::new(cal, QueryOptions::default()).unwrap());
    let occs = q
        .between(utc_ts(2025, 1, 1, 0, 0, 0), utc_ts(2030, 1, 15, 0, 0, 0))
        .unwrap();

    let starts_for = |summary_match: i64| -> Vec<i64> {
        let _ = summary_match;
        occs.iter().map(|o| o.start_utc).collect()
    };
    let _ = starts_for;

    let mut w1_mo = Vec::new();
    let mut wlast_su = Vec::new();
    let mut w1_wkst_su = Vec::new();
    for occ in occs {
        match q.calendar().component(occ.component_id).unwrap().uid() {
            Some("w1-mo") => w1_mo.push(occ.start_utc),
            Some("wlast-su") => wlast_su.push(occ.start_utc),
            Some("w1-su-wkst") => w1_wkst_su.push(occ.start_utc),
            _ => {}
        }
    }

    assert_eq!(
        w1_mo,
        vec![
            utc_ts(2025, 1, 1, 9, 0, 0),
            utc_ts(2025, 12, 29, 9, 0, 0),
            utc_ts(2027, 1, 4, 9, 0, 0),
            utc_ts(2028, 1, 3, 9, 0, 0),
            utc_ts(2029, 1, 1, 9, 0, 0),
            utc_ts(2029, 12, 31, 9, 0, 0),
        ]
    );
    assert_eq!(
        wlast_su,
        vec![
            utc_ts(2025, 12, 28, 9, 0, 0),
            utc_ts(2027, 1, 3, 9, 0, 0),
            utc_ts(2028, 1, 2, 9, 0, 0),
            utc_ts(2028, 12, 31, 9, 0, 0),
        ]
    );
    assert_eq!(
        w1_wkst_su,
        vec![
            utc_ts(2025, 1, 1, 9, 0, 0),
            utc_ts(2026, 1, 4, 9, 0, 0),
            utc_ts(2027, 1, 3, 9, 0, 0),
            utc_ts(2028, 1, 2, 9, 0, 0),
            utc_ts(2028, 12, 31, 9, 0, 0),
        ]
    );
}

#[test]
fn byweekno_interval_gt_1_cross_year_spillover() {
    // INTERVAL=3 cross-year spillover must stay within each stepped calendar year.
    let interval3_ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//icaloxide//v080-byweekno-int3//EN\r\n\
BEGIN:VEVENT\r\n\
UID:int3-2024\r\n\
DTSTART;VALUE=DATE:20241225\r\n\
DURATION:P1D\r\n\
RRULE:FREQ=YEARLY;INTERVAL=3;BYWEEKNO=1,52,53;BYDAY=SU;WKST=MO;COUNT=7\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:int3-2026\r\n\
DTSTART;VALUE=DATE:20260122\r\n\
DURATION:P1D\r\n\
RRULE:FREQ=YEARLY;INTERVAL=3;BYWEEKNO=1,52,53;BYDAY=SU;WKST=MO;COUNT=7\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal3 = Arc::new(Calendar::parse_str(interval3_ics).unwrap());
    let q3 = CalendarQuery::new(cal3, QueryOptions::default()).unwrap();
    let occs3 = q3
        .between(utc_ts(2024, 1, 1, 0, 0, 0), utc_ts(2032, 1, 1, 0, 0, 0))
        .unwrap();
    let mut d2024 = Vec::new();
    let mut d2026 = Vec::new();
    for occ in occs3 {
        match q3.calendar().component(occ.component_id).unwrap().uid() {
            Some("int3-2024") => d2024.push(occ.start_local.date),
            Some("int3-2026") => d2026.push(occ.start_local.date),
            _ => {}
        }
    }
    assert_eq!(
        d2024,
        vec![
            icaloxide_core::datetime::CalDate::new(2024, 12, 25).unwrap(),
            icaloxide_core::datetime::CalDate::new(2024, 12, 29).unwrap(),
            icaloxide_core::datetime::CalDate::new(2027, 1, 3).unwrap(),
            icaloxide_core::datetime::CalDate::new(2027, 1, 10).unwrap(),
            icaloxide_core::datetime::CalDate::new(2030, 1, 6).unwrap(),
            icaloxide_core::datetime::CalDate::new(2030, 12, 29).unwrap(),
        ]
    );
    assert_eq!(
        d2026,
        vec![
            icaloxide_core::datetime::CalDate::new(2026, 1, 22).unwrap(),
            icaloxide_core::datetime::CalDate::new(2026, 12, 27).unwrap(),
            icaloxide_core::datetime::CalDate::new(2029, 1, 7).unwrap(),
            icaloxide_core::datetime::CalDate::new(2029, 12, 30).unwrap(),
        ]
    );
}

#[test]
fn cross_timezone_dtend_preserves_end_tz_until_lt_dtstart_and_unbounded_all() {
    let ics = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:flight-1\r\n\
DTSTART;TZID=America/New_York:20260701T180000\r\n\
DTEND;TZID=Europe/Istanbul:20260702T110000\r\n\
SUMMARY:Flight JFK-IST\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:until-before\r\n\
DTSTART:20260510T090000Z\r\n\
DTEND:20260510T100000Z\r\n\
RRULE:FREQ=DAILY;UNTIL=20260501T000000Z\r\n\
SUMMARY:Never\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:historic-1850\r\n\
DTSTART:18500315T090000Z\r\n\
DTEND:18500315T100000Z\r\n\
SUMMARY:Historic\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:future-2150\r\n\
DTSTART:21500315T090000Z\r\n\
DTEND:21500315T100000Z\r\n\
SUMMARY:Future\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let q = Arc::new(CalendarQuery::new(cal, QueryOptions::default()).unwrap());
    let occs = q.all().unwrap();
    assert_eq!(occs.len(), 3, "UNTIL < DTSTART should emit 0 occurrences");

    let flight = occs
        .iter()
        .find(|o| q.calendar().component(o.component_id).unwrap().uid() == Some("flight-1"))
        .unwrap();
    assert_eq!(
        flight.start_local.tz,
        icaloxide_core::datetime::TimeZoneRef::TzId("America/New_York".into())
    );
    assert_eq!(
        flight.end_local.tz,
        icaloxide_core::datetime::TimeZoneRef::TzId("Europe/Istanbul".into())
    );
    assert_eq!(flight.end_local.date.year, 2026);
    assert_eq!(flight.end_local.date.month, 7);
    assert_eq!(flight.end_local.date.day, 2);
    assert_eq!(flight.end_local.time.hour, 11);

    let uids: Vec<_> = occs
        .iter()
        .filter_map(|o| q.calendar().component(o.component_id).unwrap().uid())
        .collect();
    assert!(uids.contains(&"historic-1850"));
    assert!(uids.contains(&"future-2150"));
}

#[test]
fn cross_tz_rdate_spring_dst_hourly_and_2150_count_all() {
    let ics = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:rd-tokyo\r\n\
DTSTART;TZID=America/New_York:20260701T090000\r\n\
DTEND;TZID=America/New_York:20260701T100000\r\n\
RDATE;TZID=Asia/Tokyo:20260705T150000\r\n\
SUMMARY:TokyoRDate\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:spring-hr\r\n\
DTSTART;TZID=Europe/Berlin:20260329T003000\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=HOURLY;COUNT=5\r\n\
SUMMARY:SpringHourly\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:cnt-2150\r\n\
DTSTART:21500101T090000Z\r\n\
DTEND:21500101T100000Z\r\n\
RRULE:FREQ=DAILY;COUNT=3\r\n\
SUMMARY:FutureCount\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let q = Arc::new(CalendarQuery::new(cal, QueryOptions::default()).unwrap());

    // Tokyo 15:00+09:00 == 06:00Z
    let tokyo_win = q
        .between(utc_ts(2026, 7, 5, 5, 0, 0), utc_ts(2026, 7, 5, 7, 0, 0))
        .unwrap();
    assert_eq!(tokyo_win.len(), 1);
    assert_eq!(tokyo_win[0].start_utc, utc_ts(2026, 7, 5, 6, 0, 0));

    // Berlin spring-forward hourly COUNT=5 must emit all 5 occurrences
    let spring_win = q
        .between(utc_ts(2026, 3, 28, 0, 0, 0), utc_ts(2026, 3, 30, 0, 0, 0))
        .unwrap();
    assert_eq!(spring_win.len(), 5);

    // Year-2150 finite COUNT=3 must appear in all() (2 + 5 + 3 = 10 total)
    let all_occs = q.all().unwrap();
    let future_cnt = all_occs
        .iter()
        .filter(|o| q.calendar().component(o.component_id).unwrap().uid() == Some("cnt-2150"))
        .count();
    assert_eq!(future_cnt, 3);
}

#[test]
fn weekly_bysetpos_period0_respects_dtstart_and_modular_impossibles_terminate_empty() {
    // Regression for WEEKLY + WKST + BYSETPOS + COUNT when earlier days in period 0 < DTSTART.
    let rule = RRule::parse("FREQ=WEEKLY;WKST=SA;BYDAY=TH,SA,FR,TU;BYSETPOS=1;COUNT=3").unwrap();
    let out = expand_rrule(
        &rule,
        ldt(2025, 4, 1, 8, 0, 0),
        None,
        None,
        None,
        IterationBudget::default(),
    )
    .unwrap();
    assert_eq!(
        out,
        vec![
            ldt(2025, 4, 1, 8, 0, 0),
            ldt(2025, 4, 5, 8, 0, 0),
            ldt(2025, 4, 12, 8, 0, 0),
        ]
    );

    // Modularly impossible rules must terminate cleanly with Ok(vec![]) rather than BudgetExceeded.
    let cases = [
        (
            "FREQ=MONTHLY;INTERVAL=3;BYMONTH=2,8,11;COUNT=3",
            ldt(2025, 7, 1, 23, 15, 0),
        ),
        (
            "FREQ=HOURLY;INTERVAL=2;BYHOUR=0,6,12,18;COUNT=5",
            ldt(2025, 7, 1, 23, 15, 0),
        ),
        (
            "FREQ=MINUTELY;INTERVAL=15;BYMINUTE=5,20;COUNT=5",
            ldt(2025, 7, 1, 10, 0, 0),
        ),
        (
            "FREQ=SECONDLY;INTERVAL=10;BYSECOND=3,7;COUNT=5",
            ldt(2025, 7, 1, 10, 0, 0),
        ),
        (
            "FREQ=DAILY;INTERVAL=7;BYDAY=MO;COUNT=5",
            ldt(2025, 4, 1, 8, 0, 0), // 2025-04-01 is Tuesday
        ),
    ];
    for (rrule_str, start) in cases {
        let r = RRule::parse(rrule_str).unwrap();
        let expanded =
            expand_rrule(&r, start, None, None, None, IterationBudget::default()).unwrap();
        assert!(
            expanded.is_empty(),
            "expected empty expansion for modularly impossible rule {rrule_str}"
        );
    }
}

#[test]
fn non_recurring_component_with_exdate_respects_exclusions() {
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:single-excluded\r\n\
DTSTART:20260701T090000Z\r\n\
DURATION:PT1H\r\n\
EXDATE:20260701T090000Z\r\n\
SUMMARY:Excluded\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:single-kept\r\n\
DTSTART:20260702T090000Z\r\n\
DURATION:PT1H\r\n\
EXDATE:20260703T090000Z\r\n\
SUMMARY:Kept\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let q = Arc::new(CalendarQuery::new(cal, QueryOptions::default()).unwrap());

    let win = q
        .between(utc_ts(2026, 6, 30, 0, 0, 0), utc_ts(2026, 7, 10, 0, 0, 0))
        .unwrap();
    assert_eq!(win.len(), 1);
    assert_eq!(
        q.calendar().component(win[0].component_id).unwrap().uid(),
        Some("single-kept")
    );

    let all_occs = q.all().unwrap();
    assert_eq!(all_occs.len(), 1);

    let streamed: Vec<_> = q
        .after(utc_ts(2026, 6, 30, 0, 0, 0))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(streamed.len(), 1);
}

#[test]
fn non_ascii_utf8_byday_and_valarm_repeat_cap() {
    for bad in [
        "FREQ=WEEKLY;BYDAY=ö",
        "FREQ=WEEKLY;BYDAY=1ö",
        "FREQ=WEEKLY;BYDAY=🚀",
    ] {
        assert!(matches!(
            RRule::parse(bad),
            Err(RRuleError::InvalidWeekday(_))
        ));
    }

    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:repeat-dos\r\n\
DTSTART:20260701T100000Z\r\n\
DURATION:PT1H\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
DESCRIPTION:Flood\r\n\
TRIGGER:-PT15M\r\n\
REPEAT:10000000\r\n\
DURATION:PT1S\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let cal = Arc::new(Calendar::parse_str(ics).unwrap());
    let opts = QueryOptions {
        components: vec![icaloxide_core::ComponentKind::VAlarm].into(),
        ..QueryOptions::default()
    };
    let q = CalendarQuery::new(cal, opts).unwrap();
    let occs = q
        .between(utc_ts(2026, 7, 1, 0, 0, 0), utc_ts(2026, 7, 31, 0, 0, 0))
        .unwrap();
    assert_eq!(occs.len(), 10_001);

    // Narrow 1-minute window inside REPEAT:10000000 with PT1S steps (11:00:00..11:01:00 = 60 occs)
    let narrow = q
        .between(utc_ts(2026, 7, 1, 11, 0, 0), utc_ts(2026, 7, 1, 11, 1, 0))
        .unwrap();
    assert_eq!(narrow.len(), 60);
    assert_eq!(narrow[0].start_utc, utc_ts(2026, 7, 1, 11, 0, 0));
    assert_eq!(narrow[59].start_utc, utc_ts(2026, 7, 1, 11, 0, 59));
}
