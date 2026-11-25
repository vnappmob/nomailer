# Recurrence conformance cases

26 synthetic recurrence cases from the P0 evaluation of recurrence libraries
(2026-11-19, D20), and six cases added for daylight-saving gaps (D32). Each
case is one iCalendar event (`ics`) and the start instants, in seconds since
the Unix epoch, of its first `limit` occurrences (`expected`). Where
`ical-rs` 0.7.1 alone yields something else, the case also holds what it
yields (`expected_ical_rs`).

The expected values are computed by `gen_cases.py` (run
`python3 gen_cases.py cases.json` with `python-dateutil` installed; it
reproduces the committed file exactly): civil expansion
with `python-dateutil` 2.9.0, then each local time resolved to an instant
with Python's `zoneinfo`. An ambiguous local time takes its first occurrence.
A nonexistent one (a daylight-saving gap) is kept, counted towards `COUNT`
and read with the offset before the gap, which is what `zoneinfo` gives with
`fold=0` (RFC 5545 erratum 4271, RFC 8984 section 1.4.5, D32); for
`expected_ical_rs` it is dropped and not counted, as the original text of
RFC 5545 section 3.3.10 says and `ical-rs` 0.7.1 does. Overrides, and the
gap cases with an override or an excluded instance, were computed by hand. This is the
maintainers' reading of RFC 5545, not an official corpus. Floating and
all-day times are read as UTC.

`tests/recurrence.rs` runs every case twice: through `ical-rs` from the
iCalendar text, checked against `expected_ical_rs` where present, and through
the core's own path, the event converted to JSCalendar and expanded by
`nomailer_core::pim::event::Series`, checked against `expected`. A change of
the `ical-rs` version must keep every case passing (D20, D32).

Not covered: `RANGE=THISANDFUTURE`, `RSCALE`, `EXRULE`, `RDATE` periods,
`EXDATE` as dates on all-day events, half-hour zones, and DST changes at the
exact start of a series.

`tests/recurrence.rs` also holds the daylight-saving gate tests
(`daylight_saving_*`): weekly events across the changes in New York, Sydney
and London keep their local time, a viewer in a zone without daylight saving
sees them move by an hour, and occurrences in a gap are kept, counted and
placed after the gap (D32; see "Daylight-saving behaviour" in the
architecture document).
