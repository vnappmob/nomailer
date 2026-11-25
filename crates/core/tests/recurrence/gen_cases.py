"""Generates cases.json, the recurrence conformance cases (D20, D32).

Usage: python3 gen_cases.py [output file]. Needs python-dateutil (2.9.0 was
used); time zones come from the standard library's zoneinfo. See README.md
for the rules the expected values follow.
"""
import sys
import json, datetime as dt
from zoneinfo import ZoneInfo
from dateutil.rrule import rrulestr
UTC=ZoneInfo("UTC")
def mk_ics(dtline, rrule=None, extra=(), overrides=()):
    L=["BEGIN:VCALENDAR","VERSION:2.0","PRODID:-//eval//EN","BEGIN:VEVENT","UID:u1","DTSTAMP:20260101T000000Z",dtline]
    if rrule: L.append("RRULE:"+rrule)
    L+=list(extra)
    L.append("DURATION:PT1H"); L.append("SUMMARY:x"); L.append("END:VEVENT")
    for o in overrides: L+=["BEGIN:VEVENT","UID:u1","DTSTAMP:20260101T000000Z"]+o+["SUMMARY:o","END:VEVENT"]
    L.append("END:VCALENDAR"); return "\r\n".join(L)+"\r\n"
def local_to_epoch(naive, tz, drop_gap=False):
    """Ambiguous local time -> first occurrence (fold=0). Nonexistent local
    time -> the offset before the gap, which is what fold=0 gives (RFC 5545
    erratum 4271, RFC 8984 1.4.5, D32); with drop_gap, None (the original
    RFC 5545 3.3.10 text, which ical-rs 0.7.1 follows)."""
    if tz is None: return int(naive.replace(tzinfo=UTC).timestamp())
    a=naive.replace(tzinfo=tz, fold=0)
    back=dt.datetime.fromtimestamp(a.timestamp(), tz).replace(tzinfo=None)
    if back!=naive and drop_gap: return None
    return int(a.timestamp())
cases=[]
def add(name, tzid, start, rrule, extra=(), overrides=(), limit=60, date=False, skip=(), exp=None, note="", exp_ical_rs=None):
    if date: dtline="DTSTART;VALUE=DATE:"+start.strftime("%Y%m%d")
    elif tzid=="UTC": dtline="DTSTART:"+start.strftime("%Y%m%dT%H%M%SZ")
    elif tzid is None: dtline="DTSTART:"+start.strftime("%Y%m%dT%H%M%S")
    else: dtline=f"DTSTART;TZID={tzid}:"+start.strftime("%Y%m%dT%H%M%S")
    ics=mk_ics(dtline,rrule,extra,overrides)
    rr_text=dtline+"\n"+"RRULE:"+rrule+"\n"+"\n".join(extra)
    if exp is None:
      def expand(drop_gap):
          parts=dict(p.split("=",1) for p in rrule.split(";"))
          count=int(parts.pop("COUNT")) if "COUNT" in parts else None
          tz=ZoneInfo(tzid) if tzid and tzid!="UTC" else None
          if "UNTIL" in parts and parts["UNTIL"].endswith("Z"):
              u=dt.datetime.strptime(parts["UNTIL"],"%Y%m%dT%H%M%SZ").replace(tzinfo=UTC)
              if tz: u=u.astimezone(tz)
              parts["UNTIL"]=u.strftime("%Y%m%dT%H%M%S")
          r2=";".join(f"{k}={v}" for k,v in parts.items())
          rs=rrulestr("RRULE:"+r2, dtstart=start, forceset=True)  # naive civil expansion
          for e in extra:
              if e.startswith("EXDATE"):
                  for v in e.split(":")[1].split(","): rs.exdate(dt.datetime.strptime(v,"%Y%m%dT%H%M%S" if "Z" not in v else "%Y%m%dT%H%M%SZ"))
              if e.startswith("RDATE"):
                  for v in e.split(":")[1].split(","): rs.rdate(dt.datetime.strptime(v,"%Y%m%dT%H%M%S"))
          out=[]
          for d in rs:
              if date: out.append(int(d.replace(tzinfo=UTC).timestamp()))
              else:
                  e=local_to_epoch(d,tz,drop_gap)
                  if e is None: continue
                  out.append(e)
              if count and len(out)>=count: break
              if len(out)>=limit: break
          return out
      exp=expand(False)
      dropped=expand(True)
      if dropped!=exp: exp_ical_rs=dropped
      else: exp_ical_rs=None
    elif exp_ical_rs==exp: exp_ical_rs=None
    c=dict(name=name,tzid=tzid,ics=ics,rrule_text=rr_text,limit=limit,skip=list(skip),expected=exp,note=note)
    if exp_ical_rs is not None: c["expected_ical_rs"]=exp_ical_rs
    cases.append(c)
D=dt.datetime
add("dst_forward_ny_count","America/New_York",D(2027,3,12,2,30),"FREQ=DAILY;COUNT=4")
add("dst_back_ny","America/New_York",D(2027,11,5,1,30),"FREQ=DAILY;COUNT=4")
add("dst_forward_sydney","Australia/Sydney",D(2027,10,1,2,30),"FREQ=DAILY;COUNT=5")
add("dst_back_sydney","Australia/Sydney",D(2027,4,2,2,30),"FREQ=DAILY;COUNT=4")
add("weekly_london_across_dst","Europe/London",D(2027,3,22,12,0),"FREQ=WEEKLY;BYDAY=MO,WE;COUNT=10")
add("monthly_last_friday","Europe/Berlin",D(2027,1,29,18,0),"FREQ=MONTHLY;BYDAY=-1FR;COUNT=12")
add("monthly_bysetpos_last_weekday","America/New_York",D(2027,1,29,9,0),"FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=8")
add("monthly_second_last_sunday","UTC",D(2027,1,24,10,0),"FREQ=MONTHLY;BYDAY=-2SU;COUNT=6")
add("yearly_byweekno","Europe/Paris",D(2027,5,17,8,0),"FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO;COUNT=5")
add("yearly_leap_day","UTC",D(2028,2,29,12,0),"FREQ=YEARLY;COUNT=4")
add("monthly_day31","Asia/Tokyo",D(2027,1,31,9,0),"FREQ=MONTHLY;COUNT=7")
add("yearly_feb_last_day","UTC",D(2027,2,28,0,0),"FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=-1;COUNT=4")
add("until_utc_weekly","America/Los_Angeles",D(2027,6,1,15,0),"FREQ=WEEKLY;UNTIL=20271231T235959Z")
add("count_vs_until_interval","UTC",D(2027,1,1,0,0),"FREQ=DAILY;INTERVAL=10;UNTIL=20270301T000000Z")
add("allday_weekly_until",None,D(2027,1,1),"FREQ=WEEKLY;UNTIL=20270201",date=True)
add("allday_monthly_byday",None,D(2027,1,4),"FREQ=MONTHLY;BYDAY=1MO;COUNT=6",date=True)
add("floating_daily",None,D(2027,1,1,9,0),"FREQ=DAILY;COUNT=3")
add("utc_hourly_interval","UTC",D(2027,1,1,0,0),"FREQ=HOURLY;INTERVAL=5;COUNT=6")
add("exdate_rdate_ny","America/New_York",D(2027,3,1,9,0),"FREQ=WEEKLY;COUNT=6",extra=["EXDATE;TZID=America/New_York:20270315T090000","RDATE;TZID=America/New_York:20270320T100000"])
add("wkst_su","UTC",D(1997,8,5,9,0),"FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU")
add("wkst_mo","UTC",D(1997,8,5,9,0),"FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO")
add("byyearday","UTC",D(2027,1,1,0,0),"FREQ=YEARLY;BYYEARDAY=1,100,200;COUNT=6")
add("long_series_20000","UTC",D(2027,1,1,0,0),"FREQ=DAILY;COUNT=20000",limit=20000)
add("far_future_infinite","Europe/London",D(2027,1,1,0,0),"FREQ=DAILY",limit=40)
# overrides: instance 2 (2027-01-08) moved to 2027-01-09 10:00 UTC
ovr=[["RECURRENCE-ID:20270108T090000Z","DTSTART:20270109T100000Z"]]
add("override_moved","UTC",D(2027,1,1,9,0),"FREQ=WEEKLY;COUNT=4",overrides=ovr,skip=["rrule"],
    exp=[int(D(2027,1,1,9,tzinfo=UTC).timestamp()),int(D(2027,1,9,10,tzinfo=UTC).timestamp()),int(D(2027,1,15,9,tzinfo=UTC).timestamp()),int(D(2027,1,22,9,tzinfo=UTC).timestamp())])
ovr2=[["RECURRENCE-ID;TZID=America/New_York:20271106T090000","DTSTART;TZID=America/New_York:20271106T140000"]]
add("override_tz_across_dst","America/New_York",D(2027,10,30,9,0),"FREQ=WEEKLY;COUNT=3",overrides=ovr2,skip=["rrule"],
    exp=None,note="expected computed without override then instance 2 replaced")
# fix expected for override_tz_across_dst
c=cases[-1]; tz=ZoneInfo("America/New_York")
c["expected"]=[local_to_epoch(D(2027,10,30,9,0),tz),local_to_epoch(D(2027,11,6,14,0),tz),local_to_epoch(D(2027,11,13,9,0),tz)]
# D32: instances in a daylight-saving gap. ical-rs 0.7.1 alone drops them and
# does not count them (expected_ical_rs); the core keeps them at the offset
# before the gap and counts them (expected).
add("dst_forward_ny_weekly","America/New_York",D(2027,2,28,2,30),"FREQ=WEEKLY;COUNT=3")
add("dst_forward_london_daily","Europe/London",D(2027,3,27,1,30),"FREQ=DAILY;COUNT=3")
add("floating_daily_across_gap",None,D(2027,3,13,2,30),"FREQ=DAILY;COUNT=3")
add("allday_daily_across_gap",None,D(2027,3,13),"FREQ=DAILY;COUNT=3",date=True)
ny=ZoneInfo("America/New_York")
def ny_at(*a, drop_gap=False): return local_to_epoch(D(*a),ny,drop_gap)
# The excluded instance on the gap day still counts towards COUNT. Without the
# core, the gap instance is not generated, so the EXDATE removes nothing.
add("dst_forward_ny_exdate_gap","America/New_York",D(2027,3,13,2,30),"FREQ=DAILY;COUNT=3",
    extra=["EXDATE;TZID=America/New_York:20270314T023000"],skip=["rrule"],
    exp=[ny_at(2027,3,13,2,30),ny_at(2027,3,15,2,30)],
    exp_ical_rs=[ny_at(2027,3,13,2,30),ny_at(2027,3,15,2,30),ny_at(2027,3,16,2,30)],
    note="expected computed by hand")
# An override of the gap instance moves it to 10:00. Without the core, the
# override's identity is still an instance but the rule does not count it, so
# the series has one occurrence more.
ovr3=[["RECURRENCE-ID;TZID=America/New_York:20270314T023000","DTSTART;TZID=America/New_York:20270314T100000"]]
add("dst_forward_ny_override_gap","America/New_York",D(2027,3,13,2,30),"FREQ=DAILY;COUNT=3",
    overrides=ovr3,skip=["rrule"],
    exp=[ny_at(2027,3,13,2,30),ny_at(2027,3,14,10,0),ny_at(2027,3,15,2,30)],
    exp_ical_rs=[ny_at(2027,3,13,2,30),ny_at(2027,3,14,10,0),ny_at(2027,3,15,2,30),ny_at(2027,3,16,2,30)],
    note="expected computed by hand")
# The repository keeps only the fields the tests read.
KEEP = ("name", "tzid", "ics", "limit", "expected", "note")
out = [{k: c[k] for k in KEEP + ("expected_ical_rs",) if k in c} for c in cases]
json.dump(out, open(sys.argv[1] if len(sys.argv) > 1 else "cases.json", "w"), indent=1)
print(len(out), "cases")
