//! Date/time helpers shared by the runtime, JSON/XML codecs, and AOT host.
//!
//! Date values store signed epoch ticks at 0.0001-second resolution
//! (`TICKS_PER_SECOND = 10_000`). Date/time components encode a naive visible
//! timestamp (no time zone) in those epoch ticks. Timezone conversions use the
//! operating system's date-aware local-time APIs so DST rules follow the host
//! zone instead of a hardcoded offset.

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

/// Ticks per second for BSL date values (0.0001-second resolution).
pub const TICKS_PER_SECOND: i64 = bsl_abi::DATE_TICKS_PER_SECOND;
/// Seconds per calendar day.
pub const SECONDS_PER_DAY: i64 = 86_400;

/// Calendar and clock components of a naive date-time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTimeParts {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

/// Converts a day count since 1970-01-01 into a proleptic Gregorian civil date.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Converts a proleptic Gregorian civil date into a day count since 1970-01-01.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era =
        year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Returns the number of days in `month` of `year`.
pub fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Splits ticks into the naive visible calendar/clock components, truncating
/// the fractional second.
pub fn ticks_to_parts(ticks: i64) -> DateTimeParts {
    let seconds = ticks.div_euclid(TICKS_PER_SECOND);
    let days = seconds.div_euclid(SECONDS_PER_DAY);
    let seconds_of_day = seconds.rem_euclid(SECONDS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    DateTimeParts {
        year,
        month,
        day,
        hour: seconds_of_day / 3_600,
        minute: (seconds_of_day % 3_600) / 60,
        second: seconds_of_day % 60,
    }
}

/// Encodes validated calendar components as naive epoch ticks.
pub fn parts_to_ticks(parts: DateTimeParts) -> Option<i64> {
    if !(1..=9999).contains(&parts.year)
        || !(1..=12).contains(&parts.month)
        || parts.day < 1
        || parts.day > days_in_month(parts.year, parts.month)
        || !(0..=23).contains(&parts.hour)
        || !(0..=59).contains(&parts.minute)
        || !(0..=59).contains(&parts.second)
    {
        return None;
    }
    let days = days_from_civil(parts.year, parts.month, parts.day);
    let seconds = days
        .checked_mul(SECONDS_PER_DAY)?
        .checked_add(parts.hour * 3_600 + parts.minute * 60 + parts.second)?;
    seconds.checked_mul(TICKS_PER_SECOND)
}

/// Formats a date as ISO 8601 naive date-time (`YYYY-MM-DDTHH:MM:SS`) with
/// the fractional second truncated and no zone suffix.
pub fn format_iso_naive(ticks: i64) -> String {
    let parts = ticks_to_parts(ticks);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        parts.year, parts.month, parts.day, parts.hour, parts.minute, parts.second
    )
}

/// Formats a date for display (`YYYY-MM-DD HH:MM:SS`), truncating the fraction.
pub fn format_naive_display(ticks: i64) -> String {
    let parts = ticks_to_parts(ticks);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        parts.year, parts.month, parts.day, parts.hour, parts.minute, parts.second
    )
}

/// Returns the tick value of the empty-date convention (0001-01-01T00:00:00).
pub fn year_one_ticks() -> i64 {
    days_from_civil(1, 1, 1) * SECONDS_PER_DAY * TICKS_PER_SECOND
}

/// Returns true when the date's whole-second timestamp equals year 1, Jan 1,
/// 00:00:00 (the year-one date treated as empty by `ЗначениеЗаполнено` and
/// the existing `Формат` presentation).
pub fn is_year_one_date_ticks(ticks: i64) -> bool {
    ticks.div_euclid(TICKS_PER_SECOND) == days_from_civil(1, 1, 1) * SECONDS_PER_DAY
}

fn saturate_i64(value: i128) -> i64 {
    if value > i128::from(i64::MAX) {
        i64::MAX
    } else if value < i128::from(i64::MIN) {
        i64::MIN
    } else {
        value as i64
    }
}

/// Converts a decimal number of seconds into ticks rounded to the nearest
/// tick, with exact halves rounded away from zero.
pub fn decimal_seconds_to_ticks(delta: &Decimal) -> i64 {
    let mantissa = delta.mantissa();
    let magnitude = mantissa.unsigned_abs();
    let scale = u32::from(delta.scale());
    let ticks_magnitude = if scale <= 4 {
        let factor = 10u128.pow(4 - scale);
        match magnitude.checked_mul(factor) {
            Some(value) => value,
            None => return if mantissa < 0 { i64::MIN } else { i64::MAX },
        }
    } else {
        let divisor = 10u128.pow(scale - 4);
        let quotient = magnitude / divisor;
        let remainder = magnitude % divisor;
        if remainder >= divisor - remainder {
            quotient.saturating_add(1)
        } else {
            quotient
        }
    };
    if ticks_magnitude > i128::MAX as u128 {
        return if mantissa < 0 { i64::MIN } else { i64::MAX };
    }
    let signed = if mantissa < 0 {
        -(ticks_magnitude as i128)
    } else {
        ticks_magnitude as i128
    };
    saturate_i64(signed)
}

/// Adds a decimal number of seconds to date ticks, rounding the delta to the
/// nearest tick half away from zero and saturating at the `i64` tick range.
pub fn date_add_seconds_rounded(ticks: i64, delta: &Decimal) -> i64 {
    ticks.saturating_add(decimal_seconds_to_ticks(delta))
}

/// Returns the exact difference `left - right` in seconds as a BSL `Value`:
/// `Int` when the difference is a whole number of seconds, otherwise a
/// `Decimal` with up to four fractional digits.
pub fn date_diff_seconds(heap: &mut Heap, left_ticks: i64, right_ticks: i64) -> Value {
    let diff = i128::from(left_ticks) - i128::from(right_ticks);
    let per_second = i128::from(TICKS_PER_SECOND);
    if diff % per_second == 0 {
        return Value::int(saturate_i64(diff / per_second));
    }
    let decimal = Decimal::from_parts(diff, 4).unwrap_or_else(|_| Decimal::from_i64(0));
    let id = heap.alloc(HeapObject::Decimal(decimal));
    Value::decimal(id)
}

/// Time-zone annotation of a parsed ISO date string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsoDateZone {
    /// No suffix: the timestamp is already a naive local date.
    Naive,
    /// `Z` suffix: the timestamp is UTC and converts through `МестноеВремя`.
    Utc,
    /// Explicit `±HH:MM` offset in seconds east of UTC.
    Offset(i64),
}

/// Result of parsing ISO naive date-time text; the fractional second is
/// truncated to whole seconds on parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedIsoDate {
    pub ticks: i64,
    pub zone: IsoDateZone,
}

impl ParsedIsoDate {
    /// Converts a zoned timestamp through the host local zone using the same
    /// semantics as `МестноеВремя`; naive timestamps pass through unchanged.
    pub fn local_ticks(self) -> i64 {
        match self.zone {
            IsoDateZone::Naive => self.ticks,
            IsoDateZone::Utc => local_from_utc_ticks(self.ticks),
            IsoDateZone::Offset(offset_seconds) => {
                let utc = self
                    .ticks
                    .saturating_sub(offset_seconds.saturating_mul(TICKS_PER_SECOND));
                local_from_utc_ticks(utc)
            }
        }
    }
}

fn iso_error(text: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Некорректная дата JSON: {text}"))
}

fn parse_ascii_digits(bytes: &[u8], start: usize, end: usize, text: &str) -> Result<i64, RuntimeError> {
    let slice = bytes
        .get(start..end)
        .ok_or_else(|| iso_error(text))?;
    let mut value = 0i64;
    for &byte in slice {
        if !byte.is_ascii_digit() {
            return Err(iso_error(text));
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Ok(value)
}

/// Parses ISO 8601 naive date-time text (`YYYY-MM-DDTHH:MM:SS[.fraction][Z|±HH:MM]`).
///
/// The fractional second is validated and truncated to whole seconds. The
/// returned [`ParsedIsoDate`] keeps the timestamp as written plus zone
/// metadata; call [`ParsedIsoDate::local_ticks`] to apply the same local-zone
/// conversion as `МестноеВремя`.
pub fn parse_iso_date(text: &str) -> Result<ParsedIsoDate, RuntimeError> {
    let bytes = text.as_bytes();
    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(iso_error(text));
    }
    let year = parse_ascii_digits(bytes, 0, 4, text)?;
    let month = parse_ascii_digits(bytes, 5, 7, text)?;
    let day = parse_ascii_digits(bytes, 8, 10, text)?;
    let hour = parse_ascii_digits(bytes, 11, 13, text)?;
    let minute = parse_ascii_digits(bytes, 14, 16, text)?;
    let second = parse_ascii_digits(bytes, 17, 19, text)?;
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return Err(iso_error(text));
    }

    let mut pos = 19usize;
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let fraction_start = pos;
        while matches!(bytes.get(pos), Some(byte) if byte.is_ascii_digit()) {
            pos += 1;
        }
        if pos == fraction_start {
            return Err(iso_error(text));
        }
    }
    let zone = if pos == bytes.len() {
        IsoDateZone::Naive
    } else if matches!(bytes.get(pos), Some(b'Z' | b'z')) {
        pos += 1;
        if pos != bytes.len() {
            return Err(iso_error(text));
        }
        IsoDateZone::Utc
    } else if matches!(bytes.get(pos), Some(b'+' | b'-')) {
        let sign = if bytes[pos] == b'+' { 1i64 } else { -1 };
        pos += 1;
        if pos + 5 != bytes.len() || bytes[pos + 2] != b':' {
            return Err(iso_error(text));
        }
        let offset_hours = parse_ascii_digits(bytes, pos, pos + 2, text)?;
        let offset_minutes = parse_ascii_digits(bytes, pos + 3, pos + 5, text)?;
        if offset_hours > 23 || offset_minutes > 59 {
            return Err(iso_error(text));
        }
        IsoDateZone::Offset(sign * (offset_hours * 3_600 + offset_minutes * 60))
    } else {
        return Err(iso_error(text));
    };

    let days = days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(SECONDS_PER_DAY)
        .and_then(|value| value.checked_add(hour * 3_600 + minute * 60 + second))
        .ok_or_else(|| iso_error(text))?;
    let ticks = seconds
        .checked_mul(TICKS_PER_SECOND)
        .ok_or_else(|| iso_error(text))?;
    Ok(ParsedIsoDate { ticks, zone })
}

/// Converts naive UTC ticks to naive local-wall-clock ticks using the host
/// time zone at that instant, preserving fractional ticks.
pub fn local_from_utc_ticks(ticks: i64) -> i64 {
    let seconds = ticks.div_euclid(TICKS_PER_SECOND);
    let fraction = ticks.rem_euclid(TICKS_PER_SECOND);
    let Some(local_seconds) = platform::local_seconds_from_utc_seconds(seconds) else {
        return ticks;
    };
    match local_seconds.checked_mul(TICKS_PER_SECOND) {
        Some(local_ticks) => local_ticks.saturating_add(fraction),
        None => ticks,
    }
}

/// Converts naive local-wall-clock ticks to naive UTC ticks using the host
/// time zone for that local date/time, preserving fractional ticks.
pub fn utc_from_local_ticks(ticks: i64) -> i64 {
    let seconds = ticks.div_euclid(TICKS_PER_SECOND);
    let fraction = ticks.rem_euclid(TICKS_PER_SECOND);
    let Some(utc_seconds) = platform::utc_seconds_from_local_seconds(seconds) else {
        return ticks;
    };
    match utc_seconds.checked_mul(TICKS_PER_SECOND) {
        Some(utc_ticks) => utc_ticks.saturating_add(fraction),
        None => ticks,
    }
}

/// Returns the current UTC instant truncated to whole seconds as naive ticks.
pub fn now_utc_seconds_ticks() -> i64 {
    let seconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        Err(error) => -i64::try_from(error.duration().as_secs()).unwrap_or(i64::MAX),
    };
    seconds.saturating_mul(TICKS_PER_SECOND)
}

/// Returns local wall-clock now (UTC now plus the local offset at that
/// instant) truncated to whole seconds as naive ticks.
pub fn now_local_seconds_ticks() -> i64 {
    local_from_utc_ticks(now_utc_seconds_ticks())
}

#[cfg(windows)]
mod platform {
    use core::ffi::c_void;

    use super::{civil_from_days, days_from_civil, days_in_month};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct WinSystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    #[allow(non_snake_case)]
    extern "system" {
        fn SystemTimeToTzSpecificLocalTime(
            time_zone: *const c_void,
            universal_time: *const WinSystemTime,
            local_time: *mut WinSystemTime,
        ) -> i32;
        fn TzSpecificLocalTimeToSystemTime(
            time_zone: *const c_void,
            local_time: *const WinSystemTime,
            universal_time: *mut WinSystemTime,
        ) -> i32;
    }

    fn system_time_from_seconds(seconds: i64) -> Option<WinSystemTime> {
        let days = seconds.div_euclid(86_400);
        let seconds_of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        if !(1..=9999).contains(&year) {
            return None;
        }
        Some(WinSystemTime {
            year: year as u16,
            month: month as u16,
            day_of_week: 0,
            day: day as u16,
            hour: (seconds_of_day / 3_600) as u16,
            minute: ((seconds_of_day % 3_600) / 60) as u16,
            second: (seconds_of_day % 60) as u16,
            milliseconds: 0,
        })
    }

    fn seconds_from_system_time(time: &WinSystemTime) -> Option<i64> {
        let year = i64::from(time.year);
        let month = i64::from(time.month);
        let day = i64::from(time.day);
        let hour = i64::from(time.hour);
        let minute = i64::from(time.minute);
        let second = i64::from(time.second);
        if !(1..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || day < 1
            || day > days_in_month(year, month)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        let days = days_from_civil(year, month, day);
        days.checked_mul(86_400)?
            .checked_add(hour * 3_600 + minute * 60 + second)
    }

    pub fn local_seconds_from_utc_seconds(seconds: i64) -> Option<i64> {
        let utc = system_time_from_seconds(seconds)?;
        let mut local = WinSystemTime::default();
        let converted =
            unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
        if converted == 0 {
            return None;
        }
        seconds_from_system_time(&local)
    }

    pub fn utc_seconds_from_local_seconds(seconds: i64) -> Option<i64> {
        let local = system_time_from_seconds(seconds)?;
        let mut utc = WinSystemTime::default();
        let converted =
            unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) };
        if converted == 0 {
            return None;
        }
        seconds_from_system_time(&utc)
    }
}

#[cfg(all(unix, target_pointer_width = "64"))]
mod platform {
    use std::os::raw::{c_char, c_int, c_long};

    use super::{civil_from_days, days_from_civil, days_in_month};

    type TimeT = c_long;

    #[repr(C)]
    #[allow(dead_code)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *const c_char,
    }

    impl Tm {
        fn blank() -> Self {
            Self {
                tm_sec: 0,
                tm_min: 0,
                tm_hour: 0,
                tm_mday: 0,
                tm_mon: 0,
                tm_year: 0,
                tm_wday: 0,
                tm_yday: 0,
                tm_isdst: 0,
                tm_gmtoff: 0,
                tm_zone: std::ptr::null(),
            }
        }
    }

    extern "C" {
        fn localtime_r(timep: *const TimeT, result: *mut Tm) -> *mut Tm;
        fn mktime(tm: *mut Tm) -> TimeT;
    }

    pub fn local_seconds_from_utc_seconds(seconds: i64) -> Option<i64> {
        let time = seconds as TimeT;
        let mut tm = Tm::blank();
        let result = unsafe { localtime_r(&time, &mut tm) };
        if result.is_null() {
            return None;
        }
        let year = i64::from(tm.tm_year) + 1900;
        let month = i64::from(tm.tm_mon) + 1;
        let day = i64::from(tm.tm_mday);
        if !(1..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || day < 1
            || day > days_in_month(year, month)
        {
            return None;
        }
        let days = days_from_civil(year, month, day);
        days.checked_mul(86_400)?.checked_add(
            i64::from(tm.tm_hour) * 3_600
                + i64::from(tm.tm_min) * 60
                + i64::from(tm.tm_sec),
        )
    }

    pub fn utc_seconds_from_local_seconds(seconds: i64) -> Option<i64> {
        let days = seconds.div_euclid(86_400);
        let seconds_of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        if !(1..=9999).contains(&year) {
            return None;
        }
        let mut tm = Tm::blank();
        tm.tm_year = (year - 1900) as c_int;
        tm.tm_mon = (month - 1) as c_int;
        tm.tm_mday = day as c_int;
        tm.tm_hour = (seconds_of_day / 3_600) as c_int;
        tm.tm_min = ((seconds_of_day % 3_600) / 60) as c_int;
        tm.tm_sec = (seconds_of_day % 60) as c_int;
        tm.tm_isdst = -1;
        let utc = unsafe { mktime(&mut tm) };
        if utc == -1 {
            // -1 is both mktime's error sentinel and the legitimate epoch
            // timestamp 1969-12-31T23:59:59Z. Round-trip through localtime_r
            // to distinguish an error from that valid value.
            let mut check = Tm::blank();
            if unsafe { localtime_r(&utc, &mut check) }.is_null() {
                return None;
            }
            let check_year = i64::from(check.tm_year) + 1900;
            let check_month = i64::from(check.tm_mon) + 1;
            let check_day = i64::from(check.tm_mday);
            if check_year != year
                || check_month != month
                || check_day != day
                || i64::from(check.tm_hour) != seconds_of_day / 3_600
                || i64::from(check.tm_min) != (seconds_of_day % 3_600) / 60
                || i64::from(check.tm_sec) != seconds_of_day % 60
            {
                return None;
            }
        }
        Some(utc as i64)
    }
}

#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
mod platform {
    pub fn local_seconds_from_utc_seconds(_seconds: i64) -> Option<i64> {
        None
    }

    pub fn utc_seconds_from_local_seconds(_seconds: i64) -> Option<i64> {
        None
    }
}

#[cfg(all(test, unix, target_pointer_width = "64"))]
mod tests {
    use super::platform;

    #[test]
    fn unix_local_utc_conversions_accept_normal_timestamps() {
        let local = 1_700_000_000i64;
        let utc = platform::utc_seconds_from_local_seconds(local)
            .expect("normal local timestamp must convert");
        assert!(utc.abs() < 10_000_000_000, "unexpected utc: {utc}");
        let back = platform::local_seconds_from_utc_seconds(utc)
            .expect("normal utc timestamp must convert");
        assert!(back.abs() < 10_000_000_000, "unexpected local: {back}");
    }
}

/// Parses a GMT offset string like `GMT+4`, `GMT+04:00`, `GMT-03:30` into
/// seconds east of UTC. Strictly validates hour/minute widths and range.
pub fn parse_gmt_offset(text: &str) -> Result<i64, RuntimeError> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("gmt") {
        rest
    } else if let Some(rest) = lower.strip_prefix("utc") {
        rest
    } else {
        return Err(RuntimeError::Bsl(format!(
            "Некорректный часовой пояс: '{text}'"
        )));
    };
    if rest.is_empty() {
        return Ok(0);
    }
    let bytes = rest.as_bytes();
    let sign = match bytes[0] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => {
            return Err(RuntimeError::Bsl(format!(
                "Некорректный часовой пояс: '{text}'"
            )))
        }
    };
    let body = &rest[1..];
    let (hours_text, minutes_text) = if let Some((hours, minutes)) = body.split_once(':') {
        if hours.is_empty() || minutes.len() != 2 || !minutes.bytes().all(|b| b.is_ascii_digit()) {
            return Err(RuntimeError::Bsl(format!(
                "Некорректный часовой пояс: '{text}'"
            )));
        }
        (hours, minutes)
    } else {
        (body, "00")
    };
    if hours_text.is_empty()
        || hours_text.len() > 2
        || !hours_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(RuntimeError::Bsl(format!(
            "Некорректный часовой пояс: '{text}'"
        )));
    }
    let hours: i64 = hours_text
        .parse()
        .map_err(|_| RuntimeError::Bsl(format!("Некорректный часовой пояс: '{text}'")))?;
    let minutes: i64 = minutes_text
        .parse()
        .map_err(|_| RuntimeError::Bsl(format!("Некорректный часовой пояс: '{text}'")))?;
    if hours > 23 || minutes > 59 {
        return Err(RuntimeError::Bsl(format!(
            "Некорректный часовой пояс: '{text}'"
        )));
    }
    Ok(sign * (hours * 3_600 + minutes * 60))
}

/// Formats a GMT offset in seconds as normalized `GMT±HH:MM`.
pub fn format_gmt_offset(seconds: i64) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let total_minutes = seconds.unsigned_abs() / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    format!("GMT{sign}{hours:02}:{minutes:02}")
}

/// Current host timezone offset in seconds east of UTC.
pub fn current_gmt_offset_seconds() -> i64 {
    let utc = now_utc_seconds_ticks();
    let local = local_from_utc_ticks(utc);
    (local - utc) / TICKS_PER_SECOND
}

/// Returns ticks for Monday 00:00:00 of the week containing `ticks`.
pub fn start_of_week_ticks(ticks: i64) -> i64 {
    let parts = ticks_to_parts(ticks);
    let days = days_from_civil(parts.year, parts.month, parts.day);
    let weekday_from_monday = (days + 3).rem_euclid(7);
    let start_days = days - weekday_from_monday;
    start_days
        .saturating_mul(SECONDS_PER_DAY)
        .saturating_mul(TICKS_PER_SECOND)
}

/// Returns ticks for Sunday 23:59:59 of the week containing `ticks`.
pub fn end_of_week_ticks(ticks: i64) -> i64 {
    let start = start_of_week_ticks(ticks);
    start
        .saturating_add((6 * SECONDS_PER_DAY + 23 * 3_600 + 59 * 60 + 59) * TICKS_PER_SECOND)
}

impl Runtime {
    pub(crate) fn builtin_date(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 6 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 6 аргументов",
                actual: args.len().to_string(),
            });
        }
        if args.len() == 1 {
            return self.date_from_single_value(args[0]);
        }
        if args.len() == 2 {
            return Err(RuntimeError::Bsl(
                "Неверное количество аргументов для функции Дата: ожидается 1 или от 3 до 6"
                    .to_string(),
            ));
        }
        let mut parts = [0i64; 6];
        for (index, arg) in args.iter().copied().enumerate() {
            if arg.tag() == ValueTag::Omitted {
                continue;
            }
            parts[index] = ops::index_to_i64(&self.heap, arg)?;
        }
        date_value_from_parts(parts)
    }

    pub(crate) fn date_from_single_value(&mut self, value: Value) -> Result<Value, RuntimeError> {
        match value.tag() {
            ValueTag::Date | ValueTag::EmptyDate => Ok(value),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(Value::empty_date()),
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                parse_date_function_text(&text)
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или Дата",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    pub(crate) fn builtin_timezone_conversion(
        &self,
        name: &str,
        args: &[Value],
        to_local: bool,
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 2 аргументов",
                actual: args.len().to_string(),
            });
        }
        let offset_seconds = if let Some(timezone) = args.get(1).copied() {
            if matches!(
                timezone.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                None
            } else if timezone.tag() == ValueTag::Str {
                let text = ops::decode_string(&self.heap, timezone)?;
                Some(crate::datetime::parse_gmt_offset(&text)?)
            } else {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, timezone),
                });
            }
        } else {
            None
        };
        match args[0].tag() {
            ValueTag::Date => {
                let ticks = args[0].as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                let converted = if let Some(offset) = offset_seconds {
                    let delta = offset.saturating_mul(crate::datetime::TICKS_PER_SECOND);
                    if to_local {
                        ticks.saturating_add(delta)
                    } else {
                        ticks.saturating_sub(delta)
                    }
                } else if to_local {
                    crate::datetime::local_from_utc_ticks(ticks)
                } else {
                    crate::datetime::utc_from_local_ticks(ticks)
                };
                Ok(Value::date_ticks(converted))
            }
            ValueTag::EmptyDate => Ok(Value::empty_date()),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Дата",
                actual: ops::type_name(&self.heap, args[0]),
            }),
        }
    }

    pub(crate) fn builtin_week_boundary(
        &self,
        name: &str,
        args: &[Value],
        start: bool,
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        match args[0].tag() {
            ValueTag::Date => {
                let ticks = args[0].as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                let result = if start {
                    crate::datetime::start_of_week_ticks(ticks)
                } else {
                    crate::datetime::end_of_week_ticks(ticks)
                };
                Ok(Value::date_ticks(result))
            }
            ValueTag::EmptyDate => Ok(Value::empty_date()),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Дата",
                actual: ops::type_name(&self.heap, args[0]),
            }),
        }
    }

    pub(crate) fn builtin_date_component(
        &self,
        name: &str,
        args: &[Value],
        component: usize,
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        let parts = match args[0].tag() {
            ValueTag::Date => {
                let ticks = args[0].as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                crate::datetime::ticks_to_parts(ticks)
            }
            ValueTag::EmptyDate => crate::datetime::DateTimeParts {
                year: 1,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Дата",
                    actual: ops::type_name(&self.heap, args[0]),
                })
            }
        };
        let value = match component {
            0 => parts.year,
            1 => parts.month,
            2 => parts.day,
            3 => parts.hour,
            4 => parts.minute,
            _ => parts.second,
        };
        Ok(Value::int(value))
    }

    pub(crate) fn builtin_current_date(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        Ok(Value::date_ticks(crate::datetime::now_local_seconds_ticks()))
    }

    pub(crate) fn builtin_current_utc_date(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        Ok(Value::date_ticks(crate::datetime::now_utc_seconds_ticks()))
    }

    pub(crate) fn builtin_timezone(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        let offset = crate::datetime::current_gmt_offset_seconds();
        let text = crate::datetime::format_gmt_offset(offset);
        Ok(self.alloc_string(&text))
    }

    pub(crate) fn builtin_available_time_zones(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        let mut values = Vec::new();
        let mut minutes = -12 * 60i64;
        while minutes <= 14 * 60 {
            let text = crate::datetime::format_gmt_offset(minutes * 60);
            values.push(self.alloc_string(&text));
            minutes += 30;
        }
        Ok(self.alloc_array(values))
    }

    pub(crate) fn builtin_timezone_presentation(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() != 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        let text = if args[0].tag() == ValueTag::Str {
            ops::decode_string(&self.heap, args[0])?
        } else {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, args[0]),
            });
        };
        let offset = crate::datetime::parse_gmt_offset(&text)?;
        let normalized = crate::datetime::format_gmt_offset(offset);
        Ok(self.alloc_string(&normalized))
    }

    pub(crate) fn builtin_standard_time_offset(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        let offset = crate::datetime::current_gmt_offset_seconds();
        Ok(Value::int(offset))
    }

    pub(crate) fn builtin_current_universal_date_millis(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        static CLOCK_BASE: OnceLock<(Instant, i64)> = OnceLock::new();
        let (start, base_millis) = CLOCK_BASE.get_or_init(|| {
            let base = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis() as i64)
                .unwrap_or(0);
            (Instant::now(), base)
        });
        let millis = base_millis.saturating_add(start.elapsed().as_millis() as i64);
        Ok(Value::int(millis))
    }
}

fn parse_date_function_text(text: &str) -> Result<Value, RuntimeError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Value::empty_date());
    }
    let inner = if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let digits: Vec<u8> = inner
        .bytes()
        .filter(|byte| byte.is_ascii_digit())
        .map(|byte| byte - b'0')
        .collect();
    if !matches!(digits.len(), 8 | 12 | 14) {
        return Err(RuntimeError::Bsl(format!("Некорректная дата: {text}")));
    }
    let number = |start: usize, end: usize| -> i64 {
        digits[start..end]
            .iter()
            .fold(0i64, |value, &digit| value * 10 + i64::from(digit))
    };
    let year = number(0, 4);
    let month = number(4, 6);
    let day = number(6, 8);
    let (hour, minute, second) = match digits.len() {
        8 => (0, 0, 0),
        12 => (number(8, 10), number(10, 12), 0),
        _ => (number(8, 10), number(10, 12), number(12, 14)),
    };
    date_value_from_parts([year, month, day, hour, minute, second])
}

fn date_value_from_parts(parts: [i64; 6]) -> Result<Value, RuntimeError> {
    let [year, month, day, hour, minute, second] = parts;
    if parts.iter().all(|&part| part == 0) {
        return Ok(Value::empty_date());
    }
    if year == 0
        || !(1..=12).contains(&month)
        || day < 1
        || day > ops::days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return Err(RuntimeError::Bsl(format!(
            "Некорректная дата: {year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        )));
    }
    let days = ops::days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)
        .and_then(|value| value.checked_add(hour * 3_600 + minute * 60 + second))
        .ok_or_else(|| RuntimeError::Bsl("Дата вне допустимого диапазона".to_string()))?;
    Ok(Value::date(seconds))
}
