use std::fmt;
use std::str::FromStr;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

const NANOS_PER_SEC: i128 = 1_000_000_000;
const SECS_PER_DAY: i128 = 86_400;

/// Minimum supported Unix epoch seconds (`0000-01-01T00:00:00Z`).
const MIN_UNIX_SECS: i64 = -62_167_219_200;

/// Maximum supported Unix epoch seconds (`9999-12-31T23:59:59Z`).
const MAX_UNIX_SECS: i64 = 253_402_300_799;

/// Minimum supported Unix epoch nanoseconds (`0000-01-01T00:00:00Z`).
const MIN_UNIX_NANOS: i128 = (MIN_UNIX_SECS as i128) * NANOS_PER_SEC;

/// Maximum supported Unix epoch nanoseconds (`9999-12-31T23:59:59.999999999Z`).
const MAX_UNIX_NANOS: i128 = ((MAX_UNIX_SECS as i128) + 1) * NANOS_PER_SEC - 1;

/// Errors returned when constructing or parsing a [`UtcTimestamp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimestampError {
    InvalidFormat(String),
    MissingUtcDesignator(String),
    NonUtcOffset(String),
    InvalidCalendarDate {
        year: i32,
        month: u8,
        day: u8,
    },
    InvalidTime {
        hour: u8,
        minute: u8,
        second: u8,
        nanos: u32,
    },
    YearOutOfRange(i32),
    OutOfRange {
        unix_nanos: i128,
    },
}

impl fmt::Display for TimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(value) => {
                write!(f, "invalid RFC 3339 UTC timestamp '{value}'")
            }
            Self::MissingUtcDesignator(value) => {
                write!(
                    f,
                    "timestamp '{value}' must include an explicit UTC designator ('Z' or '+00:00')"
                )
            }
            Self::NonUtcOffset(value) => {
                write!(
                    f,
                    "timestamp '{value}' must be in UTC ('Z' or '+00:00'), non-UTC offsets are rejected"
                )
            }
            Self::InvalidCalendarDate { year, month, day } => {
                write!(f, "invalid UTC calendar date {year:04}-{month:02}-{day:02}")
            }
            Self::InvalidTime {
                hour,
                minute,
                second,
                nanos,
            } => {
                write!(
                    f,
                    "invalid UTC time {hour:02}:{minute:02}:{second:02}.{nanos:09}"
                )
            }
            Self::YearOutOfRange(year) => {
                write!(f, "year {year} is outside the supported range 0000..=9999")
            }
            Self::OutOfRange { unix_nanos } => {
                write!(
                    f,
                    "UTC timestamp ({unix_nanos} unix nanos) is outside the supported range 0000-01-01T00:00:00Z..=9999-12-31T23:59:59.999999999Z"
                )
            }
        }
    }
}

impl std::error::Error for TimestampError {}

/// A pure UTC instant stored as nanoseconds since the Unix epoch
/// (`1970-01-01T00:00:00Z`).
///
/// This type uses pure Gregorian integer arithmetic and never accesses the
/// system clock or local timezone database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTimestamp {
    unix_nanos: i128,
}

impl UtcTimestamp {
    /// Creates a [`UtcTimestamp`] from Unix epoch seconds within years `0000..=9999`.
    pub const fn from_unix_secs(unix_secs: i64) -> Result<Self, TimestampError> {
        let unix_nanos = (unix_secs as i128) * NANOS_PER_SEC;
        if unix_secs < MIN_UNIX_SECS || unix_secs > MAX_UNIX_SECS {
            return Err(TimestampError::OutOfRange { unix_nanos });
        }
        Ok(Self { unix_nanos })
    }

    /// Creates a [`UtcTimestamp`] from Unix epoch nanoseconds within years `0000..=9999`.
    pub const fn from_unix_nanos(unix_nanos: i128) -> Result<Self, TimestampError> {
        if unix_nanos < MIN_UNIX_NANOS || unix_nanos > MAX_UNIX_NANOS {
            return Err(TimestampError::OutOfRange { unix_nanos });
        }
        Ok(Self { unix_nanos })
    }

    /// Creates a [`UtcTimestamp`] from calendar date and time components in UTC.
    pub fn from_ymd_hms_nanos(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
        nanos: u32,
    ) -> Result<Self, TimestampError> {
        if !(0..=9999).contains(&year) {
            return Err(TimestampError::YearOutOfRange(year));
        }
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return Err(TimestampError::InvalidCalendarDate { year, month, day });
        }
        if hour > 23 || minute > 59 || second > 59 || nanos >= 1_000_000_000 {
            return Err(TimestampError::InvalidTime {
                hour,
                minute,
                second,
                nanos,
            });
        }

        let days = days_from_civil(i64::from(year), u32::from(month), u32::from(day));
        let hour_secs = i128::from(hour)
            .checked_mul(3_600)
            .ok_or(TimestampError::YearOutOfRange(year))?;
        let min_secs = i128::from(minute)
            .checked_mul(60)
            .ok_or(TimestampError::YearOutOfRange(year))?;
        let secs_of_day = hour_secs
            .checked_add(min_secs)
            .and_then(|v| v.checked_add(i128::from(second)))
            .ok_or(TimestampError::YearOutOfRange(year))?;
        let total_secs = i128::from(days)
            .checked_mul(SECS_PER_DAY)
            .and_then(|v| v.checked_add(secs_of_day))
            .ok_or(TimestampError::YearOutOfRange(year))?;
        let unix_nanos = total_secs
            .checked_mul(NANOS_PER_SEC)
            .and_then(|v| v.checked_add(i128::from(nanos)))
            .ok_or(TimestampError::YearOutOfRange(year))?;
        Ok(Self { unix_nanos })
    }

    /// Parses a strict RFC 3339 UTC timestamp string such as
    /// `"2026-01-05T14:30:00Z"`, `"2026-01-05T14:30:00.123456789Z"`, or
    /// `"2026-01-05T14:30:00+00:00"`.
    ///
    /// Naive timestamps without a timezone designator and non-UTC offsets
    /// (including `"-00:00"` and `"+02:00"`) are rejected.
    pub fn parse_rfc3339_utc(input: &str) -> Result<Self, TimestampError> {
        if !input.is_ascii() {
            return Err(TimestampError::InvalidFormat(input.to_string()));
        }
        let bytes = input.as_bytes();
        // Minimum length: "YYYY-MM-DDTHH:MM:SS" (19) plus timezone suffix.
        if bytes.len() < 19
            || bytes[4] != b'-'
            || bytes[7] != b'-'
            || bytes[10] != b'T'
            || bytes[13] != b':'
            || bytes[16] != b':'
        {
            return Err(TimestampError::InvalidFormat(input.to_string()));
        }

        let year = parse_ascii_digits_i32(&input[0..4])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
        let month = parse_ascii_digits_u8(&input[5..7])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
        let day = parse_ascii_digits_u8(&input[8..10])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
        let hour = parse_ascii_digits_u8(&input[11..13])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
        let minute = parse_ascii_digits_u8(&input[14..16])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
        let second = parse_ascii_digits_u8(&input[17..19])
            .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;

        let mut rest = &input[19..];
        let nanos = if let Some(after_dot) = rest.strip_prefix('.') {
            let digit_count = after_dot
                .bytes()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digit_count == 0 || digit_count > 9 {
                return Err(TimestampError::InvalidFormat(input.to_string()));
            }
            let frac_str = &after_dot[..digit_count];
            let frac_val = frac_str
                .parse::<u32>()
                .map_err(|_| TimestampError::InvalidFormat(input.to_string()))?;
            let scale = 10_u32
                .checked_pow(
                    9_u32
                        .checked_sub(digit_count as u32)
                        .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?,
                )
                .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?;
            rest = &after_dot[digit_count..];
            frac_val
                .checked_mul(scale)
                .ok_or_else(|| TimestampError::InvalidFormat(input.to_string()))?
        } else {
            0
        };

        if rest.is_empty() {
            return Err(TimestampError::MissingUtcDesignator(input.to_string()));
        }

        if rest == "Z" || rest == "+00:00" {
            return Self::from_ymd_hms_nanos(year, month, day, hour, minute, second, nanos);
        }

        if is_offset_syntax(rest) {
            return Err(TimestampError::NonUtcOffset(input.to_string()));
        }

        Err(TimestampError::InvalidFormat(input.to_string()))
    }

    /// Returns nanoseconds since the Unix epoch (`1970-01-01T00:00:00Z`).
    pub const fn as_unix_nanos(self) -> i128 {
        self.unix_nanos
    }

    /// Returns whole seconds since the Unix epoch (floored toward negative infinity).
    pub const fn as_unix_secs(self) -> i128 {
        self.unix_nanos.div_euclid(NANOS_PER_SEC)
    }

    /// Returns the nanosecond component within the second (`0..1_000_000_000`).
    pub const fn subsec_nanos(self) -> u32 {
        self.unix_nanos.rem_euclid(NANOS_PER_SEC) as u32
    }

    /// Formats the UTC calendar date as `YYYY-MM-DD` using pure Gregorian arithmetic.
    pub fn utc_date_string(self) -> String {
        let total_secs = self.unix_nanos.div_euclid(NANOS_PER_SEC);
        let days = total_secs.div_euclid(SECS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

impl FromStr for UtcTimestamp {
    type Err = TimestampError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_rfc3339_utc(s)
    }
}

impl fmt::Display for UtcTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total_secs = self.unix_nanos.div_euclid(NANOS_PER_SEC);
        let subsec_nanos = self.unix_nanos.rem_euclid(NANOS_PER_SEC) as u32;

        let days = total_secs.div_euclid(SECS_PER_DAY);
        let secs_of_day = total_secs.rem_euclid(SECS_PER_DAY);
        let hour = secs_of_day / 3_600;
        let minute = (secs_of_day % 3_600) / 60;
        let second = secs_of_day % 60;

        let (year, month, day) = civil_from_days(days);

        if subsec_nanos == 0 {
            write!(
                f,
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
            )
        } else {
            let frac_buf = format!("{subsec_nanos:09}");
            let trimmed = frac_buf.trim_end_matches('0');
            write!(
                f,
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{trimmed}Z"
            )
        }
    }
}

impl Serialize for UtcTimestamp {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for UtcTimestamp {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse_rfc3339_utc(&value).map_err(de::Error::custom)
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_ascii_digits_i32(value: &str) -> Option<i32> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<i32>().ok()
}

fn parse_ascii_digits_u8(value: &str) -> Option<u8> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u8>().ok()
}

fn is_offset_syntax(suffix: &str) -> bool {
    if !suffix.is_ascii() {
        return false;
    }
    let bytes = suffix.as_bytes();
    if bytes.len() != 6 {
        return false;
    }
    let sign_ok = bytes[0] == b'+' || bytes[0] == b'-';
    let colon_ok = bytes[3] == b':';
    let hours = parse_ascii_digits_u8(&suffix[1..3]);
    let minutes = parse_ascii_digits_u8(&suffix[4..6]);
    matches!((sign_ok, colon_ok, hours, minutes), (true, true, Some(h), Some(m)) if h <= 23 && m <= 59)
}

/// Converts a proleptic Gregorian calendar date into days since `1970-01-01`.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` into a proleptic Gregorian `(year, month, day)`.
fn civil_from_days(days: i128) -> (i128, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_known_utc_timestamps() {
        let cases = [
            ("1970-01-01T00:00:00Z", 0_i128),
            ("2000-02-29T00:00:00Z", 951_782_400_i128 * NANOS_PER_SEC),
            ("2024-02-29T23:59:59Z", 1_709_251_199_i128 * NANOS_PER_SEC),
            ("2026-01-05T14:30:00Z", 1_767_623_400_i128 * NANOS_PER_SEC),
        ];

        for (text, expected_nanos) in cases {
            let ts = UtcTimestamp::parse_rfc3339_utc(text).expect("valid UTC timestamp");
            assert_eq!(ts.as_unix_nanos(), expected_nanos);
            assert_eq!(ts.to_string(), text);
            assert_eq!(ts.utc_date_string(), &text[0..10]);
        }
    }

    #[test]
    fn parses_fractional_seconds_and_zero_utc_offset() {
        let ts_ms = UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00.5Z").expect("valid");
        assert_eq!(ts_ms.subsec_nanos(), 500_000_000);
        assert_eq!(ts_ms.to_string(), "2026-01-05T14:30:00.5Z");

        let ts_ns =
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00.000000001Z").expect("valid");
        assert_eq!(ts_ns.subsec_nanos(), 1);
        assert_eq!(ts_ns.to_string(), "2026-01-05T14:30:00.000000001Z");

        let ts_zero_offset =
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00+00:00").expect("valid");
        let ts_z = UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00Z").expect("valid");
        assert_eq!(ts_zero_offset, ts_z);
        assert_eq!(ts_zero_offset.to_string(), "2026-01-05T14:30:00Z");

        // Pre-epoch fractional timestamp round-trips cleanly.
        let pre_epoch = UtcTimestamp::parse_rfc3339_utc("1969-12-31T23:59:59.5Z").expect("valid");
        assert_eq!(pre_epoch.as_unix_nanos(), -500_000_000);
        assert_eq!(pre_epoch.to_string(), "1969-12-31T23:59:59.5Z");
    }

    #[test]
    fn rejects_naive_non_utc_and_invalid_calendar_timestamps() {
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00"),
            Err(TimestampError::MissingUtcDesignator(_))
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00+02:00"),
            Err(TimestampError::NonUtcOffset(_))
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00-05:00"),
            Err(TimestampError::NonUtcOffset(_))
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00-00:00"),
            Err(TimestampError::NonUtcOffset(_))
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2025-02-29T00:00:00Z"),
            Err(TimestampError::InvalidCalendarDate {
                year: 2025,
                month: 2,
                day: 29
            })
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("1900-02-29T00:00:00Z"),
            Err(TimestampError::InvalidCalendarDate {
                year: 1900,
                month: 2,
                day: 29
            })
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T24:00:00Z"),
            Err(TimestampError::InvalidTime { .. })
        ));
        assert!(matches!(
            UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00.1234567890Z"),
            Err(TimestampError::InvalidFormat(_))
        ));
    }

    #[test]
    fn rejects_malformed_non_ascii_utf8_without_panicking() {
        let malformed = [
            "2026-01-01T00:00:0éZ",
            "2026-01-01T00:00:0€Z",
            "é2026-01-01T00:00:00Z",
            "2026-01-01T00:00:00.1éZ",
            "2026-01-01T00:00:00+0é:00",
            "2026-01-01T00:00:00Zé",
        ];

        for input in malformed {
            assert!(
                matches!(
                    UtcTimestamp::parse_rfc3339_utc(input),
                    Err(TimestampError::InvalidFormat(_))
                ),
                "expected InvalidFormat error for non-ASCII input '{input}'"
            );
        }
    }

    #[test]
    fn serde_round_trips_as_rfc3339_utc_string() {
        let ts = UtcTimestamp::parse_rfc3339_utc("2026-01-05T14:30:00.25Z").expect("valid");
        let encoded = serde_json::to_string(&ts).expect("serialize");
        assert_eq!(encoded, "\"2026-01-05T14:30:00.25Z\"");
        let decoded: UtcTimestamp = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, ts);
    }

    #[test]
    fn unix_constructors_round_trip_year_boundaries_and_reject_out_of_range() {
        // Lower boundary: 0000-01-01T00:00:00Z
        let min_ts = UtcTimestamp::from_unix_secs(MIN_UNIX_SECS).expect("0000-01-01 valid");
        assert_eq!(min_ts.to_string(), "0000-01-01T00:00:00Z");
        assert_eq!(
            UtcTimestamp::from_unix_nanos(MIN_UNIX_NANOS).expect("min nanos valid"),
            min_ts
        );
        let min_json = serde_json::to_string(&min_ts).expect("serialize min");
        assert_eq!(min_json, "\"0000-01-01T00:00:00Z\"");
        assert_eq!(
            serde_json::from_str::<UtcTimestamp>(&min_json).expect("deserialize min"),
            min_ts
        );

        // Upper second boundary: 9999-12-31T23:59:59Z
        let max_sec_ts =
            UtcTimestamp::from_unix_secs(MAX_UNIX_SECS).expect("9999-12-31T23:59:59Z valid");
        assert_eq!(max_sec_ts.to_string(), "9999-12-31T23:59:59Z");
        let max_sec_json = serde_json::to_string(&max_sec_ts).expect("serialize max sec");
        assert_eq!(max_sec_json, "\"9999-12-31T23:59:59Z\"");
        assert_eq!(
            serde_json::from_str::<UtcTimestamp>(&max_sec_json).expect("deserialize max sec"),
            max_sec_ts
        );

        // Upper nanosecond boundary: 9999-12-31T23:59:59.999999999Z
        let max_nano_ts = UtcTimestamp::from_unix_nanos(MAX_UNIX_NANOS).expect("max nanos valid");
        assert_eq!(max_nano_ts.to_string(), "9999-12-31T23:59:59.999999999Z");
        let max_nano_json = serde_json::to_string(&max_nano_ts).expect("serialize max nano");
        assert_eq!(max_nano_json, "\"9999-12-31T23:59:59.999999999Z\"");
        assert_eq!(
            serde_json::from_str::<UtcTimestamp>(&max_nano_json).expect("deserialize max nano"),
            max_nano_ts
        );

        // Values beyond boundaries must be rejected instead of producing unparseable strings.
        assert!(matches!(
            UtcTimestamp::from_unix_secs(MIN_UNIX_SECS - 1),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_secs(253_402_300_800),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_secs(i64::MIN),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_secs(i64::MAX),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_nanos(MIN_UNIX_NANOS - 1),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_nanos(MAX_UNIX_NANOS + 1),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_nanos(i128::MIN),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert!(matches!(
            UtcTimestamp::from_unix_nanos(i128::MAX),
            Err(TimestampError::OutOfRange { .. })
        ));
        assert_eq!(
            UtcTimestamp::from_ymd_hms_nanos(0, 1, 1, 0, 0, 0, 0).expect("0000-01-01 valid"),
            min_ts
        );
        assert_eq!(
            UtcTimestamp::from_ymd_hms_nanos(9999, 12, 31, 23, 59, 59, 999_999_999)
                .expect("9999-12-31 valid"),
            max_nano_ts
        );
        assert!(matches!(
            UtcTimestamp::from_ymd_hms_nanos(-1, 12, 31, 23, 59, 59, 0),
            Err(TimestampError::YearOutOfRange(-1))
        ));
        assert!(matches!(
            UtcTimestamp::from_ymd_hms_nanos(10_000, 1, 1, 0, 0, 0, 0),
            Err(TimestampError::YearOutOfRange(10_000))
        ));
    }
}
