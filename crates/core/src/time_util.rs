use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the current UTC timestamp formatted as `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn now_iso_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    format_epoch_utc(secs)
}

/// Formats a Unix epoch timestamp (seconds) as `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn format_epoch_utc(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs_of_day = epoch_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Parses an ISO-8601 / RFC-3339 date or timestamp into Unix epoch seconds.
#[must_use]
pub fn parse_iso_utc_epoch(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }

    let bytes = trimmed.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }

    let year: i64 = trimmed[0..4].parse().ok()?;
    let month: u32 = trimmed[5..7].parse().ok()?;
    let day: u32 = trimmed[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    if trimmed.len() == 10 {
        return Some(days * 86_400);
    }

    if !matches!(bytes.get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }

    let time_part = &trimmed[11..];
    if time_part.len() < 8
        || time_part.as_bytes().get(2) != Some(&b':')
        || time_part.as_bytes().get(5) != Some(&b':')
    {
        return None;
    }

    let hour: i64 = time_part[0..2].parse().ok()?;
    let minute: i64 = time_part[3..5].parse().ok()?;
    let second: i64 = time_part[6..8].parse().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..=60).contains(&second) {
        return None;
    }

    let mut rest = &time_part[8..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let non_digit = after_dot
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_dot.len());
        rest = &after_dot[non_digit..];
    }

    let tz_offset_secs = if rest.is_empty() || rest == "Z" || rest == "z" {
        0_i64
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.len() >= 6 {
        let sign = if rest.starts_with('+') { 1_i64 } else { -1_i64 };
        let tz_h: i64 = rest.get(1..3)?.parse().ok()?;
        let tz_m: i64 = rest.get(4..6)?.parse().ok()?;
        sign * (tz_h * 3_600 + tz_m * 60)
    } else {
        return None;
    };

    Some(days * 86_400 + hour * 3_600 + minute * 60 + second - tz_offset_secs)
}

/// Computes elapsed hours between two ISO-8601 UTC timestamps (`end - start`).
#[must_use]
pub fn hours_between(start_iso: &str, end_iso: &str) -> Option<f64> {
    let start = parse_iso_utc_epoch(start_iso)?;
    let end = parse_iso_utc_epoch(end_iso)?;
    Some((end - start) as f64 / 3600.0)
}

/// Returns `days` days ago formatted as `YYYY-MM-DD` (for GitHub search `created:<=...` filters).
#[must_use]
pub fn utc_date_days_ago(days_ago: u32) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let target = now - i64::from(days_ago) * 86_400;
    let days = target.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

// Howard Hinnant's civil-from-days / days-from-civil algorithms (public domain).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_epoch_and_parses_iso_timestamps() {
        let iso = "2026-12-01T15:30:45Z";
        let epoch = parse_iso_utc_epoch(iso).expect("parse");
        assert_eq!(format_epoch_utc(epoch), iso);

        let with_offset = parse_iso_utc_epoch("2026-12-01T21:00:45+05:30").expect("offset");
        assert_eq!(with_offset, epoch);

        let hours = hours_between("2026-12-01T00:00:00Z", "2026-12-01T12:30:00Z").expect("hours");
        assert!((hours - 12.5).abs() < 1e-6);
    }
}
