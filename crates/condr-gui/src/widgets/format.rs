//! Text the interface writes for a quantity: how long ago something was, when a commit was
//! made or a message sent, and a size in bytes.

use condr_core::protocol::RelativeAge;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use rust_i18n::t;
use std::borrow::Cow;

/// How long ago `unix_seconds` was, in the steps the CLI's `relative_age` takes and the
/// interface's words; Settings uses it too.
pub(crate) fn relative_age(unix_seconds: u64) -> Cow<'static, str> {
    match RelativeAge::since(unix_seconds) {
        RelativeAge::JustNow => t!("time.just_now"),
        RelativeAge::Minutes(count) if count == 1 => t!("time.minutes_ago.one", count = count),
        RelativeAge::Minutes(count) => t!("time.minutes_ago.other", count = count),
        RelativeAge::Hours(count) if count == 1 => t!("time.hours_ago.one", count = count),
        RelativeAge::Hours(count) => t!("time.hours_ago.other", count = count),
        RelativeAge::Days(count) if count == 1 => t!("time.days_ago.one", count = count),
        RelativeAge::Days(count) => t!("time.days_ago.other", count = count),
    }
}

pub(crate) fn file_size_text(bytes: usize) -> String {
    const KIB: f64 = 1024.;
    match bytes as f64 {
        size if size < KIB => format!("{bytes} B"),
        size if size < KIB * KIB => format!("{:.1} KiB", size / KIB),
        size => format!("{:.1} MiB", size / (KIB * KIB)),
    }
}

/// A commit's time in `zone`.
fn local_time(time: i64, zone: TimeZone) -> Option<ZonedDateTime> {
    Timestamp::from_second(time)
        .ok()
        .map(|at| at.to_zoned_datetime(zone))
}

/// A commit's date as Git Graph's table shows it, as IntelliJ's log does (ADR 0079): within
/// the hour today, how many minutes ago; then "Today 14:25" and "Yesterday 14:25"; else
/// the date and time.
pub(crate) fn commit_date(time: i64, now: &ZonedDateTime) -> String {
    let Some(at) = local_time(time, now.time_zone().clone()) else {
        return String::new();
    };
    let clock = at.strftime("%H:%M").to_string();
    let today = now.date();
    if at.date() == today {
        let seconds = now.timestamp().as_second() - at.timestamp().as_second();
        if (0..=3600).contains(&seconds) {
            let minutes = (seconds as f64 / 60.).round() as i64;
            return match minutes {
                0 => t!("time.moments_ago"),
                1 => t!("time.a_minute_ago"),
                60 => t!("time.an_hour_ago"),
                count => t!("time.minutes_ago.other", count = count),
            }
            .into_owned();
        }
        return t!("time.today_at", time = clock).into_owned();
    }
    if today.yesterday().ok() == Some(at.date()) {
        return t!("time.yesterday_at", time = clock).into_owned();
    }
    at.strftime("%Y/%m/%d %H:%M").to_string()
}

/// When a Chat's message was sent, `milliseconds` since the Unix epoch: the time of day, after
/// its date unless that is today.
pub(crate) fn message_time(milliseconds: u64, now: &ZonedDateTime) -> Option<String> {
    let at = Timestamp::from_millisecond(milliseconds.try_into().ok()?).ok()?;
    let at = at.to_zoned_datetime(now.time_zone().clone());
    let today = at.date() == now.date();
    let format = if today { "%H:%M" } else { "%Y/%m/%d %H:%M" };
    Some(at.strftime(format).to_string())
}

/// A commit's date and time of day apart, for "on 2026/11/25 at 14:25".
pub(crate) fn commit_day_and_clock(time: i64) -> (String, String) {
    local_time(time, TimeZone::system()).map_or_else(Default::default, |at| {
        (
            at.strftime("%Y/%m/%d").to_string(),
            at.strftime("%H:%M").to_string(),
        )
    })
}

/// What `relative_age` says of a commit time, which Git gives signed.
pub(crate) fn age(time: i64) -> Cow<'static, str> {
    relative_age(u64::try_from(time).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::{commit_date, file_size_text, message_time};
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    #[test]
    fn commit_dates_read_as_intellij_writes_them() {
        let now = date(2026, 11, 25)
            .at(14, 25, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let ago = |seconds: i64| commit_date(now.timestamp().as_second() - seconds, &now);
        assert_eq!(ago(20), "Moments ago");
        assert_eq!(ago(70), "A minute ago");
        assert_eq!(ago(12 * 60), "12 minutes ago");
        assert_eq!(ago(60 * 60), "1 hour ago");
        assert_eq!(ago(61 * 60), "Today 13:24");
        assert_eq!(ago(20 * 60 * 60), "Yesterday 18:25");
        assert_eq!(ago(9 * 24 * 60 * 60), "2026/11/16 14:25");
    }

    #[test]
    fn a_message_of_another_day_has_its_date() {
        let now = date(2026, 11, 25)
            .at(0, 10, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let ago = |minutes: i64| {
            let at = now.timestamp().as_millisecond() - minutes * 60_000;
            message_time(at as u64, &now).unwrap()
        };
        assert_eq!(ago(5), "00:05");
        assert_eq!(ago(15), "2026/11/24 23:55");
        assert_eq!(message_time(u64::MAX, &now), None);
    }

    #[test]
    fn sizes_read_in_the_largest_whole_unit() {
        assert_eq!(file_size_text(512), "512 B");
        assert_eq!(file_size_text(1536), "1.5 KiB");
        assert_eq!(file_size_text(3 << 20), "3.0 MiB");
    }
}
