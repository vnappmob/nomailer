# Fixtures

Synthetic iCalendar files for the calendar subscription tests (card l-01).
Written by hand for these tests; no real feed was fetched. Every host is under
`example.test`.

| File | Shape |
|---|---|
| `basic.ics` | `NAME`, `X-WR-CALNAME`, `COLOR`, `REFRESH-INTERVAL` and `X-PUBLISHED-TTL` on the calendar; a `VTIMEZONE`; a weekly event with an alarm and a moved occurrence (`RECURRENCE-ID`) with its own alarm; an all-day event with an attachment; a `VTODO` and a `VJOURNAL` |
| `changed.ics` | `basic.ics` after the publisher removed the weekly event, renamed the holiday and added one |
| `x-wr.ics` | `X-WR-CALNAME` and `X-PUBLISHED-TTL` only (below the shortest interval honoured); two events with one `UID` |
| `not-a-calendar.html` | An HTML page, as a sign-in page or an expired link returns |
