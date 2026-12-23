//! Times stored in UTC and shown on the musician's own clock.

use time::{
    Date, OffsetDateTime, PrimitiveDateTime, Time, format_description::well_known::Rfc3339,
};

/// The operating system applies the zone and daylight saving in force at `utc`.
#[cfg(windows)]
fn local(utc: OffsetDateTime) -> Option<PrimitiveDateTime> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const std::ffi::c_void,
            utc: *const SYSTEMTIME,
            local: *mut SYSTEMTIME,
        ) -> i32;
    }
    let input = SYSTEMTIME {
        wYear: utc.year().try_into().ok()?,
        wMonth: u8::from(utc.month()).into(),
        wDayOfWeek: 0,
        wDay: utc.day().into(),
        wHour: utc.hour().into(),
        wMinute: utc.minute().into(),
        wSecond: utc.second().into(),
        wMilliseconds: 0,
    };
    let mut out = input;
    // SAFETY: Both pointers refer to live structures. A null zone selects the active one.
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &input, &mut out) } == 0 {
        return None;
    }
    assemble(
        out.wYear.into(),
        out.wMonth.into(),
        out.wDay.into(),
        out.wHour.into(),
        out.wMinute.into(),
        out.wSecond.into(),
    )
}

#[cfg(unix)]
fn local(utc: OffsetDateTime) -> Option<PrimitiveDateTime> {
    use std::ffi::{c_int, c_long};
    // Every supported C library starts `struct tm` with these nine integers.
    // The tail leaves room for the zone fields, which this code never reads.
    #[repr(C)]
    struct Tm([c_int; 9], [c_long; 8]);
    unsafe extern "C" {
        fn localtime_r(stamp: *const c_long, out: *mut Tm) -> *mut Tm;
    }
    let stamp = c_long::try_from(utc.unix_timestamp()).ok()?;
    let mut out = Tm([0; 9], [0; 8]);
    // SAFETY: Both pointers are valid, and `out` is larger than the system structure.
    if unsafe { localtime_r(&stamp, &mut out) }.is_null() {
        return None;
    }
    let [second, minute, hour, day, month, year, ..] = out.0;
    assemble(year + 1900, month + 1, day, hour, minute, second.min(59))
}

fn assemble(
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
) -> Option<PrimitiveDateTime> {
    let part = |n: i32| u8::try_from(n).ok();
    Some(PrimitiveDateTime::new(
        Date::from_calendar_date(year, part(month)?.try_into().ok()?, part(day)?).ok()?,
        Time::from_hms(part(hour)?, part(minute)?, part(second)?).ok()?,
    ))
}

fn twelve(t: PrimitiveDateTime, seconds: bool) -> String {
    let (hour, half) = (t.hour(), if t.hour() < 12 { "AM" } else { "PM" });
    let hour = if hour % 12 == 0 { 12 } else { hour % 12 };
    if seconds {
        format!("{hour}:{:02}:{:02} {half}", t.minute(), t.second())
    } else {
        format!("{hour}:{:02} {half}", t.minute())
    }
}

fn day(t: Date, today: Date) -> String {
    let month = &t.month().to_string()[..3];
    match (today - t).whole_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if t.year() == today.year() => format!("{month} {}", t.day()),
        _ => format!("{month} {}, {}", t.day(), t.year()),
    }
}

fn parse(stamp: &str) -> Option<(OffsetDateTime, PrimitiveDateTime, Date)> {
    let utc = OffsetDateTime::parse(stamp, &Rfc3339).ok()?;
    let utc = utc.to_offset(time::UtcOffset::UTC);
    Some((utc, local(utc)?, local(OffsetDateTime::now_utc())?.date()))
}

/// The date on the wall.
pub(crate) fn today() -> Option<Date> {
    Some(local(OffsetDateTime::now_utc())?.date())
}

/// When something in the near future happens, such as "4:50 PM" or "Fri 4:50 PM".
pub(crate) fn upcoming(stamp: i64) -> Option<String> {
    let t = local(OffsetDateTime::from_unix_timestamp(stamp).ok()?)?;
    let clock = twelve(t, false);
    Some(match (t.date() - today()?).whole_days() {
        ..=0 => clock,
        1 => format!("tomorrow {clock}"),
        2..=6 => format!("{} {clock}", &t.weekday().to_string()[..3]),
        _ => format!("{} {}, {clock}", &t.month().to_string()[..3], t.day()),
    })
}

/// When a file was last written, such as "today, 4:50 PM" or "Dec 3, 4:50 PM".
pub(crate) fn written(at: std::time::SystemTime) -> Option<String> {
    let t = local(at.into())?;
    let day = match (today()? - t.date()).whole_days() {
        0 => "today".into(),
        1 => "yesterday".into(),
        _ => day(t.date(), today()?),
    };
    Some(format!("{day}, {}", twelve(t, false)))
}

/// Compact time for a timeline row. Today's rows need only the clock.
pub(crate) fn short(stamp: &str) -> String {
    let Some((_, t, today)) = parse(stamp) else {
        return stamp.into();
    };
    if t.date() == today {
        twelve(t, false)
    } else {
        format!("{}, {}", day(t.date(), today), twelve(t, false))
    }
}

/// Exact time for the selected checkpoint, with its age.
pub(crate) fn full(stamp: &str) -> String {
    let Some((utc, t, today)) = parse(stamp) else {
        return stamp.into();
    };
    let age = match (OffsetDateTime::now_utc() - utc).whole_seconds() {
        ..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86400 => format!("{} hr ago", s / 3600),
        s if s < 2 * 86400 => "1 day ago".into(),
        s => format!("{} days ago", s / 86400),
    };
    format!("{}, {} ({age})", day(t.date(), today), twelve(t, true))
}

#[test]
fn readable_times() {
    let at = |y, m, d, h, min, s| assemble(y, m, d, h, min, s).unwrap();
    let today = at(2026, 12, 21, 0, 0, 0).date();
    assert_eq!(twelve(at(2026, 12, 21, 0, 5, 9), true), "12:05:09 AM");
    assert_eq!(twelve(at(2026, 12, 21, 12, 0, 0), false), "12:00 PM");
    assert_eq!(day(at(2026, 12, 21, 1, 0, 0).date(), today), "Today");
    assert_eq!(day(at(2026, 12, 20, 23, 0, 0).date(), today), "Yesterday");
    assert_eq!(day(at(2026, 3, 9, 1, 0, 0).date(), today), "Mar 9");
    assert_eq!(day(at(2025, 12, 31, 1, 0, 0).date(), today), "Dec 31, 2025");
    // Zones never differ from UTC by more than 14 hours, and the minutes agree
    // with the offset, so a misread system structure cannot pass.
    let now = OffsetDateTime::now_utc();
    let zone = local(now).unwrap().assume_utc() - now.replace_nanosecond(0).unwrap();
    assert!(zone.whole_hours().abs() <= 14 && zone.whole_seconds() % 900 == 0);
    assert_eq!(short("not a time"), "not a time");
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86400 * 60);
    assert!(written(old).unwrap().contains(", 1970, "));
}
#[test]
fn a_reset_reads_like_a_plan() {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let text = |days: i64| upcoming(now + days * 86400).unwrap();
    assert!(text(0).ends_with('M'));
    assert!(text(1).starts_with("tomorrow "));
    let weekday = (today().unwrap() + time::Duration::days(4))
        .weekday()
        .to_string();
    assert!(text(4).starts_with(&weekday[..3]));
    assert!(text(20).contains(", "));
}
