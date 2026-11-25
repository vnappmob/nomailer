//! Recurrence conformance cases (D20); see `recurrence/README.md`.

// Test code may panic on unexpected input.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use ical::recur::instant::IcalRecurTimeline;
use ical::tree::cst::IcalCst;
use nomailer_core::pim::event::{Series, ViewerZone};
use serde_json::Value;

const EARLIEST: i64 = -62_000_000_000;
const LATEST: i64 = 250_000_000_000;

fn cases() -> Vec<Value> {
    serde_json::from_str(include_str!("recurrence/cases.json")).unwrap()
}

fn expected(case: &Value) -> Vec<i64> {
    starts_of(&case["expected"])
}

/// What `ical-rs` 0.7.1 alone yields, where it differs from the core: it drops
/// instances in a daylight-saving gap instead of keeping them (D32).
fn expected_ical_rs(case: &Value) -> Vec<i64> {
    match case.get("expected_ical_rs") {
        Some(v) => starts_of(v),
        None => expected(case),
    }
}

fn starts_of(v: &Value) -> Vec<i64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect()
}

fn limit(case: &Value) -> usize {
    usize::try_from(case["limit"].as_u64().unwrap()).unwrap()
}

#[test]
fn ical_rs_expands_every_case() {
    let mut failed = Vec::new();
    for case in cases() {
        let cst = IcalCst::parse(case["ics"].as_str().unwrap()).unwrap();
        let cal = cst.decode();
        let zones = ical::tzdb::zones(&cal.components, 2100);
        let timeline = IcalRecurTimeline::of_uid(&cal.components, "u1", &zones);
        let got: Vec<i64> = timeline
            .expand(EARLIEST, LATEST)
            .take(limit(&case))
            .map(|i| i.start)
            .collect();
        if got != expected_ical_rs(&case) {
            failed.push(case["name"].as_str().unwrap().to_owned());
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
    assert_eq!(cases().len(), 32);
}

/// The event of a case as JSCalendar, the way the core stores events.
fn jscalendar(case: &Value) -> serde_json::Map<String, Value> {
    let cst = IcalCst::parse(case["ics"].as_str().unwrap()).unwrap();
    let cal = cst.decode();
    let group = cal.to_jscalendar_as(ical::jscalendar::IcalJscalendarVersion::V2_0);
    let entries = group["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{}: one series expected", case["name"]);
    entries[0].as_object().unwrap().clone()
}

#[test]
fn the_core_expands_every_case_from_jscalendar() {
    let mut failed = Vec::new();
    for case in cases() {
        let body = jscalendar(&case);
        let series = Series::read(&body, 2100).unwrap();
        let mut want = expected(&case);
        // The core orders occurrences by start; the expected values are in
        // series order.
        want.sort_unstable();
        // Bound the window so an endless rule ends: the last expected start
        // is the furthest any case needs.
        let until = want.last().copied().unwrap() + 1;
        let mut got: Vec<i64> = series
            .instances(EARLIEST, until, &ViewerZone::utc())
            .into_iter()
            .map(|i| i.start)
            .collect();
        got.truncate(limit(&case));
        if got != want {
            failed.push(format!(
                "{}: got {} want {}; first {:?}",
                case["name"].as_str().unwrap(),
                got.len(),
                want.len(),
                got.iter().zip(&want).find(|(a, b)| a != b)
            ));
        }
    }
    assert!(failed.is_empty(), "failed: {failed:#?}");
}

/// A weekly 09:00 series on `zone`'s clock, four occurrences from `start`.
fn weekly_at_nine(zone: &str, start: &str) -> serde_json::Map<String, Value> {
    serde_json::json!({
        "@type": "Event", "uid": "dst", "title": "Weekly",
        "start": start, "timeZone": zone, "duration": "PT1H",
        "recurrenceRule": {"@type": "RecurrenceRule", "frequency": "weekly", "count": 4}
    })
    .as_object()
    .unwrap()
    .clone()
}

fn starts(body: &serde_json::Map<String, Value>, viewer: &ViewerZone) -> Vec<i64> {
    Series::read(body, 2100)
        .unwrap()
        .instances(EARLIEST, LATEST, viewer)
        .into_iter()
        .map(|i| i.start)
        .collect()
}

// P3 exit criterion: recurring events across a daylight-saving change keep
// their local time. Expected instants were computed with Python's
// `zoneinfo` (09:00 local each week); the step between them changes by an
// hour at the change while the wall-clock time stays 09:00.

#[test]
fn daylight_saving_new_york_spring_keeps_local_time() {
    let body = weekly_at_nine("America/New_York", "2027-03-01T09:00:00");
    let want = vec![1_803_909_600, 1_804_514_400, 1_805_115_600, 1_805_720_400];
    assert_eq!(starts(&body, &ViewerZone::utc()), want);
    // The viewer's zone does not move a zoned event.
    assert_eq!(
        starts(&body, &ViewerZone::named("Asia/Ho_Chi_Minh", 2100)),
        want
    );
}

#[test]
fn daylight_saving_sydney_autumn_keeps_local_time() {
    let body = weekly_at_nine("Australia/Sydney", "2027-03-22T09:00:00");
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_805_666_400, 1_806_271_200, 1_806_879_600, 1_807_484_400]
    );
}

#[test]
fn daylight_saving_london_autumn_keeps_local_time() {
    let body = weekly_at_nine("Europe/London", "2027-10-18T09:00:00");
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_823_846_400, 1_824_451_200, 1_825_059_600, 1_825_664_400]
    );
}

#[test]
fn daylight_saving_viewer_without_dst_sees_the_shift() {
    // In Ho Chi Minh City (UTC+7 all year) the New York meeting moves from
    // 21:00 to 20:00 local time after New York changes its clocks.
    let body = weekly_at_nine("America/New_York", "2027-03-01T09:00:00");
    let local_hours: Vec<i64> = starts(&body, &ViewerZone::named("Asia/Ho_Chi_Minh", 2100))
        .into_iter()
        .map(|s| (s + 7 * 3600).rem_euclid(86_400) / 3600)
        .collect();
    assert_eq!(local_hours, vec![21, 21, 20, 20]);
}

/// A daily series at 02:30 on `zone`'s clock from `start`, with `count`
/// occurrences or none.
fn daily(zone: &str, start: &str, count: Option<u32>) -> serde_json::Map<String, Value> {
    let mut rule = serde_json::json!({"@type": "RecurrenceRule", "frequency": "daily"});
    if let Some(count) = count {
        rule["count"] = count.into();
    }
    let mut body = weekly_at_nine(zone, start);
    body.insert("recurrenceRule".into(), rule);
    body
}

fn starts_in(body: &serde_json::Map<String, Value>, from: i64, until: i64) -> Vec<i64> {
    Series::read(body, 2100)
        .unwrap()
        .instances(from, until, &ViewerZone::utc())
        .into_iter()
        .map(|i| i.start)
        .collect()
}

// D32: an occurrence at a local time that does not exist (a daylight-saving
// gap) is kept, counted towards COUNT, and placed with the UTC offset before
// the gap (RFC 5545 erratum 4271, RFC 8984 section 1.4.5). Expected instants
// were computed with Python's `zoneinfo`, whose `fold=0` reading of a gap time
// is that offset.

#[test]
fn daylight_saving_gap_occurrence_moves_past_the_gap() {
    // 02:30 on 2027-03-14 does not exist in New York; the occurrence is at
    // 02:30 EST, which is 03:30 EDT, and the third occurrence ends the series.
    let body = daily("America/New_York", "2027-03-13T02:30:00", Some(3));
    let series = Series::read(&body, 2100).unwrap();
    let got = series.instances(EARLIEST, LATEST, &ViewerZone::utc());
    let starts: Vec<i64> = got.iter().map(|i| i.start).collect();
    // 03-13 02:30 EST, 03-14 03:30 EDT, 03-15 02:30 EDT.
    assert_eq!(starts, vec![1_804_923_000, 1_805_009_400, 1_805_092_200]);
    // The occurrence keeps its identity on the series' clock and its length.
    assert_eq!(got[1].recurrence_id.as_deref(), Some("2027-03-14T02:30:00"));
    assert!(!got[1].overridden);
    assert_eq!(got[1].end - got[1].start, 3600);
}

#[test]
fn daylight_saving_gap_occurrence_without_count() {
    // An endless series, read over a window around the change.
    let body = daily("America/New_York", "2027-03-01T02:30:00", None);
    let got = starts_in(&body, 1_804_900_000, 1_805_100_000);
    assert_eq!(got, vec![1_804_923_000, 1_805_009_400, 1_805_092_200]);
    // A window holding only the gap day finds it.
    assert_eq!(
        starts_in(&body, 1_805_000_000, 1_805_020_000),
        vec![1_805_009_400]
    );
}

#[test]
fn daylight_saving_gap_occurrence_sydney_and_london() {
    // Sydney moves its clocks from 02:00 to 03:00 on 2027-10-03.
    let body = daily("Australia/Sydney", "2027-10-02T02:30:00", Some(3));
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_822_408_200, 1_822_494_600, 1_822_577_400]
    );
    // London moves from 01:00 to 02:00 on 2027-03-28; 01:30 becomes 02:30 BST.
    let body = daily("Europe/London", "2027-03-27T01:30:00", Some(3));
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_806_111_000, 1_806_197_400, 1_806_280_200]
    );
}

#[test]
fn daylight_saving_gap_override_and_exclusion() {
    let mut body = daily("America/New_York", "2027-03-13T02:30:00", Some(3));
    body.insert(
        "recurrenceOverrides".into(),
        serde_json::json!({"2027-03-14T02:30:00": {"start": "2027-03-14T10:00:00", "title": "Moved"}}),
    );
    // The override places the gap occurrence at 10:00 EDT.
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_804_923_000, 1_805_032_800, 1_805_092_200]
    );
    body.insert(
        "recurrenceOverrides".into(),
        serde_json::json!({"2027-03-14T02:30:00": {"excluded": true}}),
    );
    // The excluded occurrence still counts towards COUNT.
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_804_923_000, 1_805_092_200]
    );
}

#[test]
fn daylight_saving_gap_overlap_unchanged() {
    // 01:30 on 2027-11-07 occurs twice in New York; the first (EDT) is kept.
    let body = daily("America/New_York", "2027-11-06T01:30:00", Some(3));
    assert_eq!(
        starts(&body, &ViewerZone::utc()),
        vec![1_825_479_000, 1_825_565_400, 1_825_655_400]
    );
}

#[test]
fn daylight_saving_gap_floating_and_all_day_unaffected() {
    // Floating and all-day events have no zone of their own; a viewer in New
    // York sees a floating 02:30 on the gap day at the viewer zone's reading.
    let mut body = daily("America/New_York", "2027-03-13T02:30:00", Some(3));
    body.remove("timeZone");
    let ny = ViewerZone::named("America/New_York", 2100);
    assert_eq!(
        starts(&body, &ny),
        vec![1_804_923_000, 1_805_009_400, 1_805_092_200]
    );
    let all_day = serde_json::json!({
        "@type": "Event", "uid": "d", "title": "Day", "start": "2027-03-13T00:00:00",
        "showWithoutTime": true, "duration": "P1D",
        "recurrenceRule": {"@type": "RecurrenceRule", "frequency": "daily", "count": 3}
    });
    let got = starts(all_day.as_object().unwrap(), &ny);
    // Local midnights: 03-13 EST, 03-14 EST, 03-15 EDT.
    assert_eq!(got, vec![1_804_914_000, 1_805_000_400, 1_805_083_200]);
}

#[test]
fn daylight_saving_gap_index_matches_the_occurrences() {
    // The store's range index covers exactly the occurrences: with the gap
    // occurrence counted, the series ends on 03-15, not 03-16.
    let body = daily("America/New_York", "2027-03-13T02:30:00", Some(3));
    let idx = nomailer_core::pim::event::index(&body);
    assert_eq!(idx.range_start, Some(1_804_923_000));
    assert_eq!(idx.range_end, Some(1_805_092_200 + 3600));
}
