//! Pure date/time arithmetic shared with the runtime core.
//!
//! Date values store signed epoch ticks at 0.0001-second resolution
//! (`TICKS_PER_SECOND = 10_000`). This module holds deterministic calendar
//! math only; host time-zone conversion lives in the domain crate.

use crate::decimal::Decimal;
use crate::heap::{Heap, HeapObject};
use crate::value::Value;

/// Date-part selector values exposed by `ЧастиДаты`.
pub const DATE_PART_DATE: i64 = 0;
pub const DATE_PART_DATETIME: i64 = 1;
pub const DATE_PART_TIME: i64 = 2;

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
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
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
