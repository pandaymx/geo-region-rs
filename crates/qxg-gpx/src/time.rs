//! Pure-Rust ISO-8601 timestamp parsing and formatting (Howard Hinnant civil calendar).

/// Converts civil date (Y-M-D) to days since Unix epoch (1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + (doe as i64) - 719_468
}

/// Converts days since Unix epoch (1970-01-01) to civil date (year, month, day).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Parses ISO-8601 timestamp string into Unix epoch milliseconds.
/// Supports `Z`, `+HH:MM`, `-HH:MM`, fractional seconds, space separator, and date-only strings.
pub fn parse_iso8601_ms(input: &str) -> Option<i64> {
    let s = input.trim();
    if s.len() < 10 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let mut hour: i64 = 0;
    let mut min: i64 = 0;
    let mut sec: i64 = 0;
    let mut ms: i64 = 0;
    let mut tz_offset_sec: i64 = 0;

    if s.len() > 10 {
        let sep = bytes[10];
        if sep != b'T' && sep != b't' && sep != b' ' {
            return None;
        }
        let mut idx = 11;
        hour = s.get(idx..idx + 2)?.parse().ok()?;
        idx += 2;
        if s.as_bytes().get(idx) != Some(&b':') {
            return None;
        }
        idx += 1;
        min = s.get(idx..idx + 2)?.parse().ok()?;
        idx += 2;
        if s.as_bytes().get(idx) == Some(&b':') {
            idx += 1;
            sec = s.get(idx..idx + 2)?.parse().ok()?;
            idx += 2;
        }
        if hour > 23 || min > 59 || sec > 60 {
            return None;
        }
        if s.as_bytes().get(idx) == Some(&b'.') {
            idx += 1;
            let frac_start = idx;
            while idx < s.len() && s.as_bytes()[idx].is_ascii_digit() {
                idx += 1;
            }
            let frac = &s[frac_start..idx];
            if !frac.is_empty() {
                let mut val: i64 = 0;
                let mut scale = 100;
                for b in frac.bytes().take(3) {
                    val += ((b - b'0') as i64) * scale;
                    scale /= 10;
                }
                ms = val;
            }
        }
        let tail = s[idx..].trim();
        if !tail.is_empty() && tail != "Z" && tail != "z" {
            let sign = match tail.as_bytes()[0] {
                b'+' => 1_i64,
                b'-' => -1_i64,
                _ => return None,
            };
            let rest = &tail[1..];
            let (oh, om) = if let Some((h, m)) = rest.split_once(':') {
                (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
            } else if rest.len() == 4 {
                (
                    rest[0..2].parse::<i64>().ok()?,
                    rest[2..4].parse::<i64>().ok()?,
                )
            } else if rest.len() == 2 {
                (rest.parse::<i64>().ok()?, 0)
            } else {
                return None;
            };
            if oh > 23 || om > 59 {
                return None;
            }
            tz_offset_sec = sign * (oh * 3600 + om * 60);
        }
    }

    let days = days_from_civil(year, month, day);
    let total_sec = days * 86_400 + hour * 3600 + min * 60 + sec - tz_offset_sec;
    Some(total_sec * 1000 + ms)
}

/// Formats epoch milliseconds as ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_iso8601_utc(epoch_ms: i64) -> String {
    let total_sec = epoch_ms.div_euclid(1000);
    let days = total_sec.div_euclid(86_400);
    let sec_of_day = total_sec.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let h = sec_of_day / 3600;
    let min = (sec_of_day % 3600) / 60;
    let sec = sec_of_day % 60;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{sec:02}Z")
}

/// Formats epoch milliseconds as `YYYY.MM.DD`.
pub fn format_date_dot(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(1000).div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}.{m:02}.{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_utc_and_offset_timestamps() {
        let utc_ms = parse_iso8601_ms("2026-10-18T00:00:00Z").unwrap();
        let cst_ms = parse_iso8601_ms("2026-10-18T08:00:00+08:00").unwrap();
        assert_eq!(utc_ms, cst_ms);
        assert_eq!(format_iso8601_utc(utc_ms), "2026-10-18T00:00:00Z");
        assert_eq!(format_date_dot(utc_ms), "2026.10.18");
    }

    #[test]
    fn parses_fractional_seconds_and_rejects_bad_input() {
        let a = parse_iso8601_ms("2026-05-01T12:30:45.250Z").unwrap();
        let b = parse_iso8601_ms("2026-05-01T12:30:45Z").unwrap();
        assert_eq!(a - b, 250);
        assert_eq!(parse_iso8601_ms("not-a-date"), None);
        assert_eq!(parse_iso8601_ms("2026-13-01T00:00:00Z"), None);
    }
}
