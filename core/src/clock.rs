//! Study clock: all "day" logic runs on either an IANA time zone (with automatic daylight
//! saving time) or a fixed UTC offset (for legacy configs or users who opt out of DST).

use chrono::{DateTime, Datelike, Duration, FixedOffset, LocalResult, NaiveDate, Offset, TimeZone, Timelike, Utc};
pub use chrono_tz::Tz;

/// Milliseconds since Unix epoch (UTC).
pub type Ts = i64;

pub const SEC: i64 = 1_000;
pub const MIN: i64 = 60 * SEC;

/// How timestamps map to local wall-clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TzSpec {
    Fixed(i32),
    Iana(Tz),
}

impl From<i32> for TzSpec {
    fn from(min: i32) -> Self {
        Self::Fixed(min)
    }
}

impl TzSpec {
    /// Parse an optional IANA identifier, falling back to a fixed UTC offset in minutes.
    pub fn parse(iana: Option<&str>, fallback_min: i32) -> Self {
        iana.and_then(|s| s.trim().parse::<Tz>().ok()).map(Self::Iana).unwrap_or(Self::Fixed(fallback_min))
    }

    /// Exact UTC offset in minutes at timestamp `ts`.
    pub fn offset_min(self, ts: Ts) -> i32 {
        local(ts, self).offset().local_minus_utc() / 60
    }

    pub fn iana_name(self) -> Option<&'static str> {
        match self {
            Self::Iana(z) => Some(z.name()),
            Self::Fixed(_) => None,
        }
    }
}

/// Parse an IANA zone name (case-sensitive or trimmed canonical name).
pub fn parse_iana(name: &str) -> Option<Tz> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<Tz>().ok().or_else(|| {
        chrono_tz::TZ_VARIANTS.iter().copied().find(|z| z.name().eq_ignore_ascii_case(trimmed))
    })
}

/// Every built-in IANA time zone (sorted by canonical name).
pub fn all_iana_zones() -> &'static [Tz] {
    &chrono_tz::TZ_VARIANTS
}

pub fn now_ts() -> Ts {
    Utc::now().timestamp_millis()
}

fn fixed_offset(tz_offset_min: i32) -> FixedOffset {
    FixedOffset::east_opt(tz_offset_min * 60).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap())
}

pub fn local(ts: Ts, tz: impl Into<TzSpec>) -> DateTime<FixedOffset> {
    let utc = DateTime::<Utc>::from_timestamp_millis(ts).unwrap_or_default();
    match tz.into() {
        TzSpec::Fixed(min) => utc.with_timezone(&fixed_offset(min)),
        TzSpec::Iana(zone) => {
            let zoned = utc.with_timezone(&zone);
            utc.with_timezone(&zoned.offset().fix())
        }
    }
}

pub fn local_date(ts: Ts, tz: impl Into<TzSpec>) -> NaiveDate {
    local(ts, tz).date_naive()
}

pub fn minute_of_day(ts: Ts, tz: impl Into<TzSpec>) -> u32 {
    let l = local(ts, tz);
    l.hour() * 60 + l.minute()
}

/// 0 = Monday.
pub fn weekday_index(ts: Ts, tz: impl Into<TzSpec>) -> usize {
    local(ts, tz).weekday().num_days_from_monday() as usize
}

/// Timestamp of `minute` on the local date of `ts`.
pub fn at_minute(ts: Ts, tz: impl Into<TzSpec>, minute: u32) -> Ts {
    let tz = tz.into();
    date_minute(local_date(ts, tz), tz, minute)
}

/// Timestamp of `minute` after local midnight of `date`; may run past 24:00 into the next day.
/// For IANA zones, resolves the real local wall clock across DST transitions.
pub fn date_minute(date: NaiveDate, tz: impl Into<TzSpec>, minute: u32) -> Ts {
    match tz.into() {
        TzSpec::Fixed(tz_offset_min) => {
            let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp_millis();
            midnight + minute as i64 * MIN - tz_offset_min as i64 * MIN
        }
        TzSpec::Iana(zone) => {
            let extra_days = (minute / 1440) as i64;
            let rem = minute % 1440;
            let target_date = date + Duration::days(extra_days);
            let naive = target_date.and_hms_opt(rem / 60, rem % 60, 0).unwrap_or_default();
            match zone.from_local_datetime(&naive) {
                LocalResult::Single(dt) => dt.timestamp_millis(),
                LocalResult::Ambiguous(early, _) => early.timestamp_millis(),
                LocalResult::None => {
                    // Spring-forward gap (e.g. 02:30 when clocks jump 02:00 -> 03:00):
                    // step forward to the first valid wall time after the gap.
                    let shifted = naive + Duration::minutes(60);
                    match zone.from_local_datetime(&shifted) {
                        LocalResult::Single(dt) => dt.timestamp_millis(),
                        LocalResult::Ambiguous(early, _) => early.timestamp_millis(),
                        LocalResult::None => naive.and_utc().timestamp_millis(),
                    }
                }
            }
        }
    }
}

/// "23:00", "7:05" -> minutes after midnight.
pub fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60 && s.trim().len() <= 5).then_some(h * 60 + m)
}

pub fn hm(ts: Ts, tz: impl Into<TzSpec>) -> String {
    local(ts, tz).format("%H:%M").to_string()
}

pub fn iso(ts: Ts, tz: impl Into<TzSpec>) -> String {
    local(ts, tz).format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moscow_minutes() {
        // 2026-09-28 19:00:00 UTC == 22:00 MSK
        let ts = DateTime::parse_from_rfc3339("2026-09-28T19:00:00Z").unwrap().timestamp_millis();
        assert_eq!(minute_of_day(ts, 180), 22 * 60);
        assert_eq!(at_minute(ts, 180, 22 * 60), ts);
        assert_eq!(weekday_index(ts, 180), 0);
        // 01:00 MSK of the next day counted from 2026-09-28
        let next = DateTime::parse_from_rfc3339("2026-09-28T22:00:00Z").unwrap().timestamp_millis();
        assert_eq!(date_minute(local_date(ts, 180), 180, 25 * 60), next);
    }

    #[test]
    fn iana_dst_transitions() {
        let bratislava = TzSpec::parse(Some("Europe/Bratislava"), 60);
        // Winter (CET = UTC+1): 2026-01-15 21:00Z == 22:00 local
        let winter = DateTime::parse_from_rfc3339("2026-01-15T21:00:00Z").unwrap().timestamp_millis();
        assert_eq!(bratislava.offset_min(winter), 60);
        assert_eq!(hm(winter, bratislava), "22:00");
        assert_eq!(date_minute(NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(), bratislava, 22 * 60), winter);

        // Summer (CEST = UTC+2): 2026-07-15 20:00Z == 22:00 local
        let summer = DateTime::parse_from_rfc3339("2026-07-15T20:00:00Z").unwrap().timestamp_millis();
        assert_eq!(bratislava.offset_min(summer), 120);
        assert_eq!(hm(summer, bratislava), "22:00");
        assert_eq!(date_minute(NaiveDate::from_ymd_opt(2026, 7, 15).unwrap(), bratislava, 22 * 60), summer);

        // Spring-forward day (2026-03-29 in Europe/Bratislava: clocks jump 02:00 -> 03:00):
        // 22:00 is UTC+2 (20:00Z), and 02:30 (gap) resolves cleanly without panicking.
        let spring_day = NaiveDate::from_ymd_opt(2026, 3, 29).unwrap();
        let spring_22 = DateTime::parse_from_rfc3339("2026-03-29T20:00:00Z").unwrap().timestamp_millis();
        assert_eq!(date_minute(spring_day, bratislava, 22 * 60), spring_22);
        let gap = date_minute(spring_day, bratislava, 2 * 60 + 30);
        assert_eq!(hm(gap, bratislava), "03:30");

        // Fall-back day (2026-10-25): 22:00 is UTC+1 (21:00Z).
        let fall_day = NaiveDate::from_ymd_opt(2026, 10, 25).unwrap();
        let fall_22 = DateTime::parse_from_rfc3339("2026-10-25T21:00:00Z").unwrap().timestamp_millis();
        assert_eq!(date_minute(fall_day, bratislava, 22 * 60), fall_22);
    }

    #[test]
    fn hm_parsing() {
        assert_eq!(parse_hm("23:00"), Some(1380));
        assert_eq!(parse_hm("7:05"), Some(425));
        assert_eq!(parse_hm("24:00"), None);
        assert_eq!(parse_hm("12:60"), None);
        assert_eq!(parse_hm("2300"), None);
    }
}
