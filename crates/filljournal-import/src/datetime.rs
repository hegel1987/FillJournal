use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::format::{parse as chrono_parse, Fixed, Item, Parsed, StrftimeItems};
use chrono::{DateTime, Duration, FixedOffset, LocalResult, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use filljournal_calc::UtcTimestamp;
use serde::{Deserialize, Serialize};

use crate::error::ImportError;
use crate::mapping::{TimestampConfig, TimezoneConfig};

/// User selection for a DST transition question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DstResolutionChoice {
    /// Fall-back fold: pick the earlier (pre-transition / daylight) UTC instant.
    Earlier,
    /// Fall-back fold: pick the later (post-transition / standard) UTC instant.
    Later,
    /// Spring-forward gap: interpret wall time using the pre-transition offset.
    PreTransitionOffset,
    /// Spring-forward gap: interpret wall time using the post-transition offset.
    PostTransitionOffset,
    /// Explicitly reject this row as invalid.
    RejectRow,
}

/// Optional bulk policy explicitly selected by the user for DST fall-back folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DstFoldChoice {
    Earlier,
    Later,
}

/// A concrete selectable timezone option surfaced in user prompts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimezoneCandidate {
    /// Value to pass back in `timezoneOverride` or `abbreviationResolutions`.
    pub value: String,
    /// Human-readable description of the timezone choice.
    pub label: String,
}

/// A concrete selectable UTC interpretation surfaced for a DST transition prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DstTransitionOption {
    pub choice: DstResolutionChoice,
    pub label: String,
    pub offset: String,
    pub abbreviation: String,
    pub timestamp_utc: Option<String>,
}

/// Parsed timezone specification accepted from configuration or user answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTimezone {
    Iana(Tz),
    Fixed(FixedOffset),
}

impl ResolvedTimezone {
    pub fn display_name(&self) -> String {
        match self {
            Self::Iana(tz) => tz.name().to_string(),
            Self::Fixed(offset) => format_fixed_offset(*offset),
        }
    }
}

/// Outcome of resolving a single CSV timestamp cell to a canonical UTC instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimestampOutcome {
    Resolved(UtcTimestamp),
    NeedsMissingTimezone {
        raw_value: String,
    },
    NeedsAbbreviation {
        abbreviation: String,
        candidates: Vec<TimezoneCandidate>,
        raw_value: String,
    },
    NeedsDstFold {
        question_id: String,
        timezone: String,
        raw_value: String,
        options: Vec<DstTransitionOption>,
    },
    NeedsDstGap {
        question_id: String,
        timezone: String,
        raw_value: String,
        options: Vec<DstTransitionOption>,
    },
    Rejected {
        raw_value: String,
        reason: String,
    },
}

/// Context passed into timestamp resolution containing user answers from a
/// previous preview round-trip.
pub struct TimestampResolverContext<'a> {
    pub config: &'a TimestampConfig,
    pub timezone_override: Option<ResolvedTimezone>,
    pub abbreviation_resolutions: &'a BTreeMap<String, ResolvedTimezone>,
    pub dst_resolutions: &'a BTreeMap<String, DstResolutionChoice>,
    pub default_dst_fold_choice: Option<DstFoldChoice>,
}

/// Parses a user-provided timezone string (either `"UTC"`, an IANA timezone name
/// such as `"America/New_York"`, or a fixed numeric offset such as `"+02:00"`).
///
/// Rejects ambiguous abbreviations such as `"CST"` or `"EST"` so they cannot be
/// silently misapplied.
pub fn parse_unambiguous_timezone(input: &str) -> Result<ResolvedTimezone, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("timezone must not be empty".to_string());
    }
    if trimmed.eq_ignore_ascii_case("UTC") || trimmed.eq_ignore_ascii_case("Z") {
        return Ok(ResolvedTimezone::Iana(Tz::UTC));
    }
    if let Ok(offset) = parse_fixed_utc_offset(trimmed) {
        return Ok(ResolvedTimezone::Fixed(offset));
    }

    let upper = trimmed.to_ascii_uppercase();
    if lookup_ambiguous_abbreviation(&upper).is_some() {
        return Err(format!(
            "'{trimmed}' is an ambiguous timezone abbreviation; specify an explicit IANA timezone (e.g. 'America/New_York') or numeric offset (e.g. '-05:00')"
        ));
    }

    // Require canonical IANA zone names (containing '/' or UTC/GMT/Etc) rather than
    // legacy POSIX/abbreviated aliases inside chrono-tz such as EST/CET/MST.
    if !trimmed.contains('/') {
        return Err(format!(
            "'{trimmed}' is not an unambiguous IANA timezone or numeric UTC offset (use e.g. 'UTC', 'America/New_York', 'Europe/Helsinki', or '+02:00')"
        ));
    }

    let tz = Tz::from_str(trimmed)
        .map_err(|_| format!("'{trimmed}' is not a recognized IANA timezone"))?;
    Ok(ResolvedTimezone::Iana(tz))
}

/// Parses a numeric UTC offset in `±HH:MM` or `±HHMM` format.
///
/// Rejects `"-00:00"` / `"-0000"` because RFC 3339 defines negative zero offset
/// as "unknown local offset".
pub fn parse_fixed_utc_offset(input: &str) -> Result<FixedOffset, String> {
    let trimmed = input.trim();
    if !trimmed.is_ascii() {
        return Err(format!("invalid UTC offset '{input}'"));
    }
    let bytes = trimmed.as_bytes();
    let (sign, hour_str, min_str) = match bytes.len() {
        6 if (bytes[0] == b'+' || bytes[0] == b'-') && bytes[3] == b':' => {
            (bytes[0], &trimmed[1..3], &trimmed[4..6])
        }
        5 if bytes[0] == b'+' || bytes[0] == b'-' => (bytes[0], &trimmed[1..3], &trimmed[3..5]),
        _ => {
            return Err(format!(
                "invalid UTC offset '{input}' (expected ±HH:MM or ±HHMM)"
            ));
        }
    };

    if !hour_str.bytes().all(|b| b.is_ascii_digit()) || !min_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(format!("invalid UTC offset '{input}'"));
    }
    let hours: i32 = hour_str
        .parse()
        .map_err(|_| format!("invalid UTC offset '{input}'"))?;
    let minutes: i32 = min_str
        .parse()
        .map_err(|_| format!("invalid UTC offset '{input}'"))?;
    if hours > 23 || minutes > 59 {
        return Err(format!("UTC offset '{input}' is out of range"));
    }
    if sign == b'-' && hours == 0 && minutes == 0 {
        return Err(
            "offset '-00:00' represents an unknown local offset and is rejected".to_string(),
        );
    }

    let total_secs = hours * 3_600 + minutes * 60;
    let offset = if sign == b'+' {
        FixedOffset::east_opt(total_secs)
    } else {
        FixedOffset::west_opt(total_secs)
    };
    offset.ok_or_else(|| format!("UTC offset '{input}' is out of range"))
}

/// Validates and parses the optional timezone override and abbreviation answers
/// supplied in `ImportPreviewOptions`.
pub fn parse_option_timezones(
    timezone_override: Option<&str>,
    abbreviation_resolutions: &BTreeMap<String, String>,
) -> Result<(Option<ResolvedTimezone>, BTreeMap<String, ResolvedTimezone>), ImportError> {
    let parsed_override =
        match timezone_override {
            None => None,
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => Some(parse_unambiguous_timezone(raw).map_err(|detail| {
                ImportError::InvalidOption {
                    field: "timezoneOverride",
                    detail,
                }
            })?),
        };

    let mut parsed_abbrevs = BTreeMap::new();
    for (abbr, target) in abbreviation_resolutions {
        let key = abbr.trim().to_ascii_uppercase();
        if key.is_empty() {
            return Err(ImportError::InvalidOption {
                field: "abbreviationResolutions",
                detail: "abbreviation key must not be empty".to_string(),
            });
        }
        let resolved =
            parse_unambiguous_timezone(target).map_err(|detail| ImportError::InvalidOption {
                field: "abbreviationResolutions",
                detail: format!("abbreviation '{abbr}': {detail}"),
            })?;
        parsed_abbrevs.insert(key, resolved);
    }

    Ok((parsed_override, parsed_abbrevs))
}

/// Returns common IANA timezone choices offered when a CSV contains naive
/// timestamps without a timezone.
pub fn common_timezone_candidates() -> Vec<TimezoneCandidate> {
    vec![
        TimezoneCandidate {
            value: "UTC".to_string(),
            label: "UTC (+00:00)".to_string(),
        },
        TimezoneCandidate {
            value: "America/New_York".to_string(),
            label: "America/New_York (US Eastern)".to_string(),
        },
        TimezoneCandidate {
            value: "America/Chicago".to_string(),
            label: "America/Chicago (US Central)".to_string(),
        },
        TimezoneCandidate {
            value: "Europe/London".to_string(),
            label: "Europe/London (UK)".to_string(),
        },
        TimezoneCandidate {
            value: "Europe/Berlin".to_string(),
            label: "Europe/Berlin (Central European)".to_string(),
        },
        TimezoneCandidate {
            value: "Europe/Helsinki".to_string(),
            label: "Europe/Helsinki (Eastern European)".to_string(),
        },
        TimezoneCandidate {
            value: "Asia/Tokyo".to_string(),
            label: "Asia/Tokyo (Japan)".to_string(),
        },
    ]
}

/// Validates a configured timestamp format pattern in a declarative JSON mapping.
///
/// Rejects malformed `strftime` patterns and `%Z` (`Fixed::TimezoneName`) because
/// `chrono`'s `%Z` parser consumes arbitrary timezone tokens without recording an
/// offset, which could silently discard explicit offsets or ambiguous abbreviations.
pub fn validate_timestamp_format(fmt: &str) -> Result<(), String> {
    let trimmed = fmt.trim();
    if trimmed.is_empty() {
        return Err("timestamp format entries must not be empty".to_string());
    }
    if trimmed.eq_ignore_ascii_case("rfc3339") {
        return Ok(());
    }
    for item in StrftimeItems::new(trimmed) {
        match item {
            Item::Error => {
                return Err(format!("invalid strftime timestamp format '{fmt}'"));
            }
            Item::Fixed(Fixed::TimezoneName) => {
                return Err(format!(
                    "timestamp format '{fmt}' uses '%Z', which discards timezone names/offsets; omit '%Z' so trailing timezone tokens are parsed explicitly"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Resolves a CSV timestamp string (with optional per-row timezone column) to a
/// canonical `UtcTimestamp` or a structured user prompt when the timezone or
/// daylight-saving transition is ambiguous.
pub fn resolve_timestamp(
    raw_value: &str,
    row_timezone_cell: Option<&str>,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    let trimmed = raw_value.trim();
    if trimmed.is_empty() {
        return TimestampOutcome::Rejected {
            raw_value: raw_value.to_string(),
            reason: "timestamp is empty".to_string(),
        };
    }

    let row_tz_trimmed = row_timezone_cell
        .map(str::trim)
        .filter(|value| !value.is_empty());

    // Step 1: Parse directly against every configured format using `chrono::format::Parsed`
    // AND classify every non-structural literal segment in the format through the shared
    // fail-closed timezone classifier. Any timestamp that states UTC, an explicit offset
    // (including RFC 3339 `-00:00`, `%s`, `GMT+05:30`, `UTC+5:30`, `(UTC):`), an IANA zone,
    // or a timezone abbreviation (`[CST]:`, `AMT`, etc.) at any position is honored, asked,
    // or rejected on unrecognized/conflicting markers — never silently replaced by default TZ.
    match parse_direct_with_formats(trimmed, &ctx.config.formats) {
        DirectParseOutcome::ExplicitUtc { ts, offset_secs } => {
            if let Some(col_tz) = row_tz_trimmed {
                return reconcile_explicit_utc_with_timezone_column(
                    ts,
                    offset_secs,
                    col_tz,
                    raw_value,
                    ctx,
                );
            }
            return TimestampOutcome::Resolved(ts);
        }
        DirectParseOutcome::WithTimezone { naive, tz } => {
            return apply_inline_timezone_with_optional_column(
                naive,
                trimmed,
                raw_value,
                tz,
                row_tz_trimmed,
                line_number,
                field_name,
                ctx,
            );
        }
        DirectParseOutcome::Naive(naive) => {
            return apply_timezone_to_naive(
                naive,
                trimmed,
                row_tz_trimmed,
                line_number,
                field_name,
                ctx,
            );
        }
        DirectParseOutcome::Error(reason) => {
            return TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason,
            };
        }
        DirectParseOutcome::NoMatch => {}
    }

    // Step 2: Check for trailing or leading whitespace-separated inline timezone markers
    // (including multi-token offset units such as "UTC - 0800", "- 0800", "GMT +05:30",
    // "2026-01-05 14:30:00 CST", "[CST]: 2026-01-05 14:30:00", "(UTC): 2026-01-05 14:30:00").
    for (date_part, tz_segment) in whitespace_timezone_split_candidates(trimmed) {
        match parse_direct_with_formats(date_part, &ctx.config.formats) {
            DirectParseOutcome::Naive(naive) => {
                let inline_tz = classify_value_timezone_segment(tz_segment);
                return apply_inline_timezone_with_optional_column(
                    naive,
                    trimmed,
                    raw_value,
                    inline_tz,
                    row_tz_trimmed,
                    line_number,
                    field_name,
                    ctx,
                );
            }
            DirectParseOutcome::Error(reason) => {
                return TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                };
            }
            DirectParseOutcome::ExplicitUtc { .. }
            | DirectParseOutcome::WithTimezone { .. }
            | DirectParseOutcome::NoMatch => {}
        }
    }

    // Step 3: Check for an attached (no-whitespace) trailing timezone/offset marker
    // when the configured format itself omitted an offset specifier (for example
    // `2026-01-01T10:00:00+05:30`, `2026-01-01T10:00:00GMT+05:30`,
    // `2026-01-01T10:00:00UTC-0800`, `2026-01-01T10:00:00(UTC):`, `2026-01-01T10:00:00Z`).
    for (prefix, suffix) in attached_trailing_marker_candidates(trimmed) {
        match parse_direct_with_formats(prefix, &ctx.config.formats) {
            DirectParseOutcome::Naive(naive) => {
                let attached_tz = classify_value_timezone_segment(suffix);
                return apply_inline_timezone_with_optional_column(
                    naive,
                    trimmed,
                    raw_value,
                    attached_tz,
                    row_tz_trimmed,
                    line_number,
                    field_name,
                    ctx,
                );
            }
            DirectParseOutcome::Error(reason) => {
                return TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                };
            }
            DirectParseOutcome::ExplicitUtc { .. }
            | DirectParseOutcome::WithTimezone { .. }
            | DirectParseOutcome::NoMatch => {}
        }
    }

    TimestampOutcome::Rejected {
        raw_value: raw_value.to_string(),
        reason: format!(
            "unable to parse '{trimmed}' with configured timestamp formats {:?}",
            ctx.config.formats
        ),
    }
}

/// Unified classification result shared across timestamp values (inline tokens,
/// attached suffixes, timezone columns) and every literal segment of `strftime`
/// format patterns.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ClassifiedTimezoneToken {
    /// Explicit UTC designator (`Z`, `UTC`, `GMT`) or numeric offset (`±H`, `±HH`,
    /// `±H:MM`, `±HH:MM`, `±HHMM`, `±H:MM:SS`, `±HH:MM:SS`, with optional `UTC`/`GMT`
    /// prefix, including RFC 3339 `-00:00`).
    ExplicitOffset(FixedOffset),
    /// Unambiguous canonical IANA timezone (`America/New_York`, `Europe/Helsinki`, ...).
    Iana(Tz),
    /// Well-formed timezone abbreviation (`CST`, `AMT`, `QXT`, ...) requiring user
    /// confirmation unless already answered in `abbreviation_resolutions`.
    Abbreviation(String),
    /// A timezone marker was present but could not be understood; MUST fail closed
    /// (reject the row with its line number) and never fall back to the default timezone.
    Unrecognized { reason: String },
}

fn classified_timezones_agree(a: &ClassifiedTimezoneToken, b: &ClassifiedTimezoneToken) -> bool {
    match (a, b) {
        (
            ClassifiedTimezoneToken::ExplicitOffset(x),
            ClassifiedTimezoneToken::ExplicitOffset(y),
        ) => x.local_minus_utc() == y.local_minus_utc(),
        (ClassifiedTimezoneToken::Iana(x), ClassifiedTimezoneToken::Iana(y)) => x == y,
        (ClassifiedTimezoneToken::Abbreviation(x), ClassifiedTimezoneToken::Abbreviation(y)) => {
            x.eq_ignore_ascii_case(y)
        }
        _ => false,
    }
}

enum SingleFormatMatch {
    ExplicitUtc {
        ts: UtcTimestamp,
        offset_secs: i32,
    },
    WithTimezone {
        naive: NaiveDateTime,
        tz: ClassifiedTimezoneToken,
    },
    Naive(NaiveDateTime),
    Error(String),
}

enum DirectParseOutcome {
    ExplicitUtc {
        ts: UtcTimestamp,
        offset_secs: i32,
    },
    WithTimezone {
        naive: NaiveDateTime,
        tz: ClassifiedTimezoneToken,
    },
    Naive(NaiveDateTime),
    Error(String),
    NoMatch,
}

fn parse_direct_with_formats(input: &str, formats: &[String]) -> DirectParseOutcome {
    let mut explicit_matches: Vec<(UtcTimestamp, i32)> = Vec::new();
    let mut tz_matches: Vec<(NaiveDateTime, ClassifiedTimezoneToken)> = Vec::new();
    let mut naive_matches: Vec<NaiveDateTime> = Vec::new();
    let mut first_error: Option<String> = None;

    for fmt in formats {
        match parse_single_format(input, fmt) {
            Some(SingleFormatMatch::ExplicitUtc { ts, offset_secs }) => {
                if !explicit_matches.iter().any(|(prev_ts, _)| *prev_ts == ts) {
                    explicit_matches.push((ts, offset_secs));
                }
            }
            Some(SingleFormatMatch::WithTimezone { naive, tz }) => {
                if !tz_matches
                    .iter()
                    .any(|(n, prev)| *n == naive && classified_timezones_agree(prev, &tz))
                {
                    tz_matches.push((naive, tz));
                }
            }
            Some(SingleFormatMatch::Naive(naive)) => {
                if !naive_matches.contains(&naive) {
                    naive_matches.push(naive);
                }
            }
            Some(SingleFormatMatch::Error(err)) if first_error.is_none() => {
                first_error = Some(err);
            }
            Some(SingleFormatMatch::Error(_)) => {}
            None => {}
        }
    }

    if !explicit_matches.is_empty() {
        return if explicit_matches.len() == 1 {
            let (ts, offset_secs) = explicit_matches[0];
            DirectParseOutcome::ExplicitUtc { ts, offset_secs }
        } else {
            DirectParseOutcome::Error(
                "timestamp matched multiple configured formats with conflicting dates".to_string(),
            )
        };
    }

    if !tz_matches.is_empty() {
        return if tz_matches.len() == 1 {
            let (naive, tz) = tz_matches.remove(0);
            DirectParseOutcome::WithTimezone { naive, tz }
        } else {
            DirectParseOutcome::Error(
                "timestamp matched multiple configured formats with conflicting dates".to_string(),
            )
        };
    }

    if !naive_matches.is_empty() {
        return if naive_matches.len() == 1 {
            DirectParseOutcome::Naive(naive_matches[0])
        } else {
            DirectParseOutcome::Error(
                "timestamp matched multiple configured formats with conflicting dates".to_string(),
            )
        };
    }

    match first_error {
        Some(err) => DirectParseOutcome::Error(err),
        None => DirectParseOutcome::NoMatch,
    }
}

fn parse_single_format(input: &str, fmt: &str) -> Option<SingleFormatMatch> {
    if fmt.eq_ignore_ascii_case("rfc3339") {
        let mut parsed = Parsed::new();
        chrono_parse(&mut parsed, input, [Item::Fixed(Fixed::RFC3339)].iter()).ok()?;
        if let Err(reason) = validate_fractional_second_precision(input, &parsed) {
            return Some(SingleFormatMatch::Error(reason));
        }
        return convert_chrono_parsed(&parsed, None);
    }

    let items: Vec<Item<'_>> = StrftimeItems::new(fmt).collect();
    // Refuse malformed strftime items or `%Z` defensively even if a profile bypassed `validate()`.
    for item in &items {
        if matches!(item, Item::Error | Item::Fixed(Fixed::TimezoneName)) {
            return None;
        }
    }

    let mut parsed = Parsed::new();
    chrono_parse(&mut parsed, input, items.iter()).ok()?;
    if let Err(reason) = validate_fractional_second_precision(input, &parsed) {
        return Some(SingleFormatMatch::Error(reason));
    }
    let segment_tz = match extract_format_segment_timezone(&items, parsed.offset) {
        Ok(tz) => tz,
        Err(reason) => return Some(SingleFormatMatch::Error(reason)),
    };
    convert_chrono_parsed(&parsed, segment_tz)
}

/// Rejects fractional seconds exceeding FillJournal's nanosecond `UtcTimestamp`
/// precision (maximum 9 digits) so `chrono`'s sub-nanosecond truncation can never
/// collapse distinct timestamps into false duplicates.
fn validate_fractional_second_precision(input: &str, parsed: &Parsed) -> Result<(), String> {
    if parsed.nanosecond.is_none() {
        return Ok(());
    }
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'.' | b',') {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let frac_digits = end - start;
            if frac_digits > 9 {
                return Err(format!(
                    "timestamp fractional seconds have {frac_digits} digits, exceeding supported nanosecond precision (maximum 9 digits)"
                ));
            }
            i = end;
        } else {
            i += 1;
        }
    }
    Ok(())
}

fn is_pure_offset_specifier(item: &Item<'_>) -> bool {
    matches!(
        item,
        Item::Fixed(
            Fixed::TimezoneOffset
                | Fixed::TimezoneOffsetColon
                | Fixed::TimezoneOffsetDoubleColon
                | Fixed::TimezoneOffsetTripleColon
                | Fixed::TimezoneOffsetZ
                | Fixed::TimezoneOffsetColonZ
        )
    )
}

fn format_offset_secs_for_segment(total_secs: i32) -> String {
    let sign = if total_secs >= 0 { '+' } else { '-' };
    let abs = total_secs.abs();
    let hours = abs / 3_600;
    let minutes = (abs % 3_600) / 60;
    let seconds = abs % 60;
    if seconds == 0 {
        format!("{sign}{hours:02}:{minutes:02}")
    } else {
        format!("{sign}{hours:02}:{minutes:02}:{seconds:02}")
    }
}

struct FormatSegment {
    text: String,
    between_specifiers: bool,
    after_second: bool,
}

fn convert_chrono_parsed(
    parsed: &Parsed,
    literal_tz: Option<ClassifiedTimezoneToken>,
) -> Option<SingleFormatMatch> {
    // Unix epoch timestamps (`%s`) are unambiguously UTC instants.
    if parsed.timestamp.is_some() {
        if let Some(lit) = literal_tz {
            match lit {
                ClassifiedTimezoneToken::ExplicitOffset(o) if o.local_minus_utc() == 0 => {}
                ClassifiedTimezoneToken::Unrecognized { reason } => {
                    return Some(SingleFormatMatch::Error(reason));
                }
                _ => {
                    return Some(SingleFormatMatch::Error(
                        "epoch timestamp format contains conflicting timezone marker".to_string(),
                    ));
                }
            }
        }
        let dt = parsed.to_datetime_with_timezone(&Utc).ok()?;
        return Some(match chrono_utc_to_filljournal_ts(dt) {
            Ok(ts) => SingleFormatMatch::ExplicitUtc { ts, offset_secs: 0 },
            Err(reason) => SingleFormatMatch::Error(reason),
        });
    }

    // Any format specifier that parsed an explicit offset (`%+`, `%z`, `%:z`,
    // `%::z`, `%:::z`, `%#z`, RFC 3339, RFC 2822) populates `parsed.offset`.
    // Per RFC 3339 §4.3, `-00:00` has `offset == 0` meaning the UTC instant is
    // known while the local display offset is unknown, so it resolves directly to UTC.
    if let Some(offset_secs) = parsed.offset {
        match literal_tz {
            Some(ClassifiedTimezoneToken::ExplicitOffset(lit_offset))
                if lit_offset.local_minus_utc() != offset_secs =>
            {
                return Some(SingleFormatMatch::Error(
                    "timestamp contains conflicting explicit UTC offsets".to_string(),
                ));
            }
            Some(ClassifiedTimezoneToken::Unrecognized { reason }) => {
                return Some(SingleFormatMatch::Error(reason));
            }
            Some(ClassifiedTimezoneToken::Iana(_) | ClassifiedTimezoneToken::Abbreviation(_)) => {
                return Some(SingleFormatMatch::Error(
                    "timestamp format contains both a numeric UTC offset and a literal timezone marker"
                        .to_string(),
                ));
            }
            _ => {}
        }
        let dt = parsed.to_datetime().ok()?;
        return Some(match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
            Ok(ts) => SingleFormatMatch::ExplicitUtc { ts, offset_secs },
            Err(reason) => SingleFormatMatch::Error(reason),
        });
    }

    let naive = parsed.to_naive_datetime_with_offset(0).ok()?;

    // If the custom format itself consumed any literal timezone marker at any position
    // (leading, middle, or trailing), preserve, ask, or reject it — never fall back to naive.
    match literal_tz {
        Some(ClassifiedTimezoneToken::ExplicitOffset(offset)) => {
            let dt = offset.from_local_datetime(&naive).single()?;
            Some(match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
                Ok(ts) => SingleFormatMatch::ExplicitUtc {
                    ts,
                    offset_secs: offset.local_minus_utc(),
                },
                Err(reason) => SingleFormatMatch::Error(reason),
            })
        }
        Some(ClassifiedTimezoneToken::Unrecognized { reason }) => {
            Some(SingleFormatMatch::Error(reason))
        }
        Some(
            tz @ (ClassifiedTimezoneToken::Iana(_) | ClassifiedTimezoneToken::Abbreviation(_)),
        ) => Some(SingleFormatMatch::WithTimezone { naive, tz }),
        None => Some(SingleFormatMatch::Naive(naive)),
    }
}

/// Inspects EVERY contiguous literal segment of a `strftime` format string
/// (leading, middle, and trailing) through the shared fail-closed timezone
/// classifier.
///
/// Pure offset format specifiers (`%z`, `%:z`, `%::z`, `%:::z`, `%#z`) are
/// substituted directly into the surrounding segment using their parsed offset so
/// prefixed forms such as `GMT%:z`, `UTC%z`, `[GMT%:z]:`, and `UTC %z` stay one
/// atomic offset unit instead of being split into conflicting `UTC` + offset pieces.
///
/// Any unrecognized, incomplete, or conflicting marker fails closed with `Err(...)`
/// so the mapping default timezone is never applied silently.
fn extract_format_segment_timezone(
    items: &[Item<'_>],
    parsed_offset_secs: Option<i32>,
) -> Result<Option<ClassifiedTimezoneToken>, String> {
    let mut segments: Vec<FormatSegment> = Vec::new();
    let mut current = String::new();
    let mut seen_non_offset_spec = false;
    let mut prev_was_second = false;

    for item in items {
        match item {
            Item::Literal(s) | Item::Space(s) => current.push_str(s),
            Item::OwnedLiteral(s) | Item::OwnedSpace(s) => current.push_str(s),
            item if is_pure_offset_specifier(item) => {
                if let Some(secs) = parsed_offset_secs {
                    current.push_str(&format_offset_secs_for_segment(secs));
                }
            }
            Item::Numeric(num, _) => {
                if !current.is_empty() {
                    segments.push(FormatSegment {
                        text: std::mem::take(&mut current),
                        between_specifiers: seen_non_offset_spec,
                        after_second: prev_was_second,
                    });
                }
                seen_non_offset_spec = true;
                prev_was_second = matches!(num, chrono::format::Numeric::Second);
            }
            Item::Fixed(fixed) => {
                if !current.is_empty() {
                    segments.push(FormatSegment {
                        text: std::mem::take(&mut current),
                        between_specifiers: seen_non_offset_spec,
                        after_second: prev_was_second,
                    });
                }
                seen_non_offset_spec = true;
                prev_was_second = matches!(
                    fixed,
                    Fixed::Nanosecond
                        | Fixed::Nanosecond3
                        | Fixed::Nanosecond6
                        | Fixed::Nanosecond9
                );
            }
            Item::Error => {}
        }
    }
    if !current.is_empty() {
        segments.push(FormatSegment {
            text: current,
            between_specifiers: false,
            after_second: prev_was_second,
        });
    }

    let mut found: Vec<ClassifiedTimezoneToken> = Vec::new();
    for seg in &segments {
        collect_segment_timezones(
            &seg.text,
            true,
            seg.between_specifiers,
            seg.after_second,
            &mut found,
        )?;
    }

    merge_classified_timezones(found)
}

fn reconcile_explicit_utc_with_timezone_column(
    ts: UtcTimestamp,
    timestamp_offset_secs: i32,
    col_tz: &str,
    raw_value: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    let classified = classify_value_timezone_segment(col_tz);
    reconcile_explicit_utc_with_classified_tz(
        ts,
        timestamp_offset_secs,
        classified,
        col_tz,
        "timezone column",
        raw_value,
        ctx,
    )
}

fn reconcile_explicit_utc_with_classified_tz(
    ts: UtcTimestamp,
    explicit_offset_secs: i32,
    other_tz: ClassifiedTimezoneToken,
    other_label: &str,
    other_role: &str,
    raw_value: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    let offset_label = FixedOffset::east_opt(explicit_offset_secs)
        .map(format_fixed_offset)
        .unwrap_or_else(|| format!("{explicit_offset_secs}s"));

    let utc_dt = i64::try_from(ts.as_unix_secs())
        .ok()
        .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, ts.subsec_nanos()));

    match other_tz {
        ClassifiedTimezoneToken::ExplicitOffset(other_offset) => {
            if other_offset.local_minus_utc() == explicit_offset_secs {
                TimestampOutcome::Resolved(ts)
            } else {
                TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason: format!(
                        "conflicting timestamp offset '{offset_label}' and {other_role} '{other_label}'"
                    ),
                }
            }
        }
        ClassifiedTimezoneToken::Iana(iana_tz) => {
            let matches_at_instant = utc_dt
                .map(|dt| dt.with_timezone(&iana_tz).offset().fix().local_minus_utc())
                == Some(explicit_offset_secs);
            if matches_at_instant {
                TimestampOutcome::Resolved(ts)
            } else {
                TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason: format!(
                        "conflicting timestamp offset '{offset_label}' and {other_role} '{other_label}'"
                    ),
                }
            }
        }
        ClassifiedTimezoneToken::Abbreviation(abbr) => {
            if let Some(resolved) = ctx.abbreviation_resolutions.get(&abbr) {
                let other_offset_secs = match resolved {
                    ResolvedTimezone::Fixed(fixed) => Some(fixed.local_minus_utc()),
                    ResolvedTimezone::Iana(iana_tz) => {
                        utc_dt.map(|dt| dt.with_timezone(iana_tz).offset().fix().local_minus_utc())
                    }
                };
                if other_offset_secs == Some(explicit_offset_secs) {
                    TimestampOutcome::Resolved(ts)
                } else {
                    let resolved_offset_label = other_offset_secs
                        .and_then(FixedOffset::east_opt)
                        .map(format_fixed_offset)
                        .unwrap_or_else(|| "unknown".to_string());
                    TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason: format!(
                            "conflicting timestamp offset '{offset_label}' and {other_role} '{other_label}' (resolved to '{}', offset '{resolved_offset_label}')",
                            resolved.display_name()
                        ),
                    }
                }
            } else {
                // An ambiguous abbreviation is not itself a conflict; ask the user
                // first, then compare the chosen zone against the explicit offset.
                let candidates = lookup_ambiguous_abbreviation(&abbr)
                    .unwrap_or_else(common_timezone_candidates);
                TimestampOutcome::NeedsAbbreviation {
                    abbreviation: abbr,
                    candidates,
                    raw_value: raw_value.to_string(),
                }
            }
        }
        ClassifiedTimezoneToken::Unrecognized { reason } => TimestampOutcome::Rejected {
            raw_value: raw_value.to_string(),
            reason: format!(
                "invalid {other_role} '{other_label}' alongside explicit offset '{offset_label}': {reason}"
            ),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_inline_timezone_with_optional_column(
    naive: NaiveDateTime,
    trimmed: &str,
    raw_value: &str,
    inline_tz: ClassifiedTimezoneToken,
    row_tz_trimmed: Option<&str>,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    let Some(col_tz) = row_tz_trimmed else {
        return apply_classified_timezone(naive, trimmed, inline_tz, line_number, field_name, ctx);
    };

    if let ClassifiedTimezoneToken::Unrecognized { reason } = inline_tz {
        return TimestampOutcome::Rejected {
            raw_value: raw_value.to_string(),
            reason,
        };
    }

    let col_classified = classify_value_timezone_segment(col_tz);
    if let ClassifiedTimezoneToken::Unrecognized { reason } = col_classified {
        return TimestampOutcome::Rejected {
            raw_value: raw_value.to_string(),
            reason: format!("invalid timezone column '{col_tz}': {reason}"),
        };
    }

    // If the inline marker is an explicit fixed offset, compute the UTC instant and
    // reconcile it with the timezone column (asking if the column is an ambiguous abbreviation).
    if let ClassifiedTimezoneToken::ExplicitOffset(fixed) = inline_tz {
        return match fixed.from_local_datetime(&naive) {
            LocalResult::Single(dt) => match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
                Ok(ts) => reconcile_explicit_utc_with_classified_tz(
                    ts,
                    fixed.local_minus_utc(),
                    col_classified,
                    col_tz,
                    "timezone column",
                    raw_value,
                    ctx,
                ),
                Err(reason) => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                },
            },
            _ => TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason: "timestamp outside supported range".to_string(),
            },
        };
    }

    if classified_timezones_agree(&inline_tz, &col_classified) {
        return apply_classified_timezone(naive, trimmed, inline_tz, line_number, field_name, ctx);
    }

    // Symmetric case: timezone column is an explicit fixed offset while inline is
    // IANA or an abbreviation. Pin the instant with the explicit offset and reconcile.
    if let ClassifiedTimezoneToken::ExplicitOffset(col_offset) = col_classified {
        let inline_label = match &inline_tz {
            ClassifiedTimezoneToken::Iana(tz) => tz.name().to_string(),
            ClassifiedTimezoneToken::Abbreviation(abbr) => abbr.clone(),
            _ => trimmed.to_string(),
        };
        return match col_offset.from_local_datetime(&naive) {
            LocalResult::Single(dt) => match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
                Ok(ts) => reconcile_explicit_utc_with_classified_tz(
                    ts,
                    col_offset.local_minus_utc(),
                    inline_tz,
                    &inline_label,
                    "inline timezone",
                    raw_value,
                    ctx,
                ),
                Err(reason) => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                },
            },
            _ => TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason: "timestamp outside supported range".to_string(),
            },
        };
    }

    // If either side is an unresolved abbreviation, ask the user before checking compatibility.
    let resolve_non_explicit =
        |tok: ClassifiedTimezoneToken| -> Result<ResolvedTimezone, TimestampOutcome> {
            match tok {
                ClassifiedTimezoneToken::Iana(tz) => Ok(ResolvedTimezone::Iana(tz)),
                ClassifiedTimezoneToken::Abbreviation(abbr) => {
                    if let Some(resolved) = ctx.abbreviation_resolutions.get(&abbr) {
                        Ok(*resolved)
                    } else {
                        let candidates = lookup_ambiguous_abbreviation(&abbr)
                            .unwrap_or_else(common_timezone_candidates);
                        Err(TimestampOutcome::NeedsAbbreviation {
                            abbreviation: abbr,
                            candidates,
                            raw_value: raw_value.to_string(),
                        })
                    }
                }
                ClassifiedTimezoneToken::ExplicitOffset(fixed) => {
                    Ok(ResolvedTimezone::Fixed(fixed))
                }
                ClassifiedTimezoneToken::Unrecognized { reason } => {
                    Err(TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason,
                    })
                }
            }
        };

    let inline_resolved = match resolve_non_explicit(inline_tz) {
        Ok(tz) => tz,
        Err(outcome) => return outcome,
    };
    let col_resolved = match resolve_non_explicit(col_classified) {
        Ok(tz) => tz,
        Err(outcome) => return outcome,
    };

    reconcile_resolved_timezones(
        naive,
        trimmed,
        raw_value,
        inline_resolved,
        col_resolved,
        col_tz,
        line_number,
        field_name,
        ctx,
    )
}

#[allow(clippy::too_many_arguments)]
fn reconcile_resolved_timezones(
    naive: NaiveDateTime,
    trimmed: &str,
    raw_value: &str,
    inline_resolved: ResolvedTimezone,
    col_resolved: ResolvedTimezone,
    col_tz: &str,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    if inline_resolved == col_resolved {
        return localize_naive_in_resolved_tz(
            naive,
            trimmed,
            inline_resolved,
            line_number,
            field_name,
            ctx,
        );
    }

    match (inline_resolved, col_resolved) {
        (ResolvedTimezone::Fixed(a), ResolvedTimezone::Fixed(b)) => {
            if a.local_minus_utc() == b.local_minus_utc() {
                localize_naive_in_resolved_tz(
                    naive,
                    trimmed,
                    ResolvedTimezone::Fixed(a),
                    line_number,
                    field_name,
                    ctx,
                )
            } else {
                TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason: format!(
                        "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                        format_fixed_offset(a)
                    ),
                }
            }
        }
        (ResolvedTimezone::Fixed(fixed), ResolvedTimezone::Iana(iana))
        | (ResolvedTimezone::Iana(iana), ResolvedTimezone::Fixed(fixed)) => {
            match fixed.from_local_datetime(&naive) {
                LocalResult::Single(dt) => {
                    let utc_dt = dt.with_timezone(&Utc);
                    let iana_offset_secs =
                        utc_dt.with_timezone(&iana).offset().fix().local_minus_utc();
                    if iana_offset_secs == fixed.local_minus_utc() {
                        match chrono_utc_to_filljournal_ts(utc_dt) {
                            Ok(ts) => TimestampOutcome::Resolved(ts),
                            Err(reason) => TimestampOutcome::Rejected {
                                raw_value: raw_value.to_string(),
                                reason,
                            },
                        }
                    } else {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                                inline_resolved.display_name()
                            ),
                        }
                    }
                }
                _ => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason: "timestamp outside supported range".to_string(),
                },
            }
        }
        (ResolvedTimezone::Iana(tz_a), ResolvedTimezone::Iana(tz_b)) => {
            match (
                tz_a.from_local_datetime(&naive),
                tz_b.from_local_datetime(&naive),
            ) {
                (LocalResult::Single(a), LocalResult::Single(b)) => {
                    if a.with_timezone(&Utc) == b.with_timezone(&Utc) {
                        match chrono_utc_to_filljournal_ts(a.with_timezone(&Utc)) {
                            Ok(ts) => TimestampOutcome::Resolved(ts),
                            Err(reason) => TimestampOutcome::Rejected {
                                raw_value: raw_value.to_string(),
                                reason,
                            },
                        }
                    } else {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                                tz_a.name()
                            ),
                        }
                    }
                }
                (
                    LocalResult::Ambiguous(a_early, a_late),
                    LocalResult::Ambiguous(b_early, b_late),
                ) => {
                    if a_early.with_timezone(&Utc) == b_early.with_timezone(&Utc)
                        && a_late.with_timezone(&Utc) == b_late.with_timezone(&Utc)
                    {
                        // Both zones (e.g. America/Chicago and US/Central) share the exact same
                        // DST fall-back fold transition; preserve the DST fold question/answer.
                        localize_naive_in_resolved_tz(
                            naive,
                            trimmed,
                            ResolvedTimezone::Iana(tz_a),
                            line_number,
                            field_name,
                            ctx,
                        )
                    } else {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                                tz_a.name()
                            ),
                        }
                    }
                }
                (LocalResult::Single(single), LocalResult::Ambiguous(early, late))
                | (LocalResult::Ambiguous(early, late), LocalResult::Single(single)) => {
                    let single_utc = single.with_timezone(&Utc);
                    if single_utc == early.with_timezone(&Utc)
                        || single_utc == late.with_timezone(&Utc)
                    {
                        match chrono_utc_to_filljournal_ts(single_utc) {
                            Ok(ts) => TimestampOutcome::Resolved(ts),
                            Err(reason) => TimestampOutcome::Rejected {
                                raw_value: raw_value.to_string(),
                                reason,
                            },
                        }
                    } else {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                                tz_a.name()
                            ),
                        }
                    }
                }
                (LocalResult::None, LocalResult::None) => {
                    let boundaries_match = match (
                        find_dst_gap_boundary_offsets(tz_a, naive),
                        find_dst_gap_boundary_offsets(tz_b, naive),
                    ) {
                        (Some((a_pre, _, a_post, _)), Some((b_pre, _, b_post, _))) => {
                            a_pre.local_minus_utc() == b_pre.local_minus_utc()
                                && a_post.local_minus_utc() == b_post.local_minus_utc()
                        }
                        _ => false,
                    };
                    if boundaries_match {
                        // Both zones (e.g. America/Chicago and US/Central) share the exact same
                        // DST spring-forward gap transition; preserve the DST gap question/answer.
                        localize_naive_in_resolved_tz(
                            naive,
                            trimmed,
                            ResolvedTimezone::Iana(tz_a),
                            line_number,
                            field_name,
                            ctx,
                        )
                    } else {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                                tz_a.name()
                            ),
                        }
                    }
                }
                _ => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason: format!(
                        "conflicting inline timezone '{}' and timezone column '{col_tz}'",
                        tz_a.name()
                    ),
                },
            }
        }
    }
}

fn merge_classified_timezones(
    found: Vec<ClassifiedTimezoneToken>,
) -> Result<Option<ClassifiedTimezoneToken>, String> {
    let mut resolved: Option<ClassifiedTimezoneToken> = None;
    for marker in found {
        match (&resolved, &marker) {
            (None, _) => resolved = Some(marker),
            (Some(prev), next) if classified_timezones_agree(prev, next) => {}
            _ => {
                return Err(
                    "timestamp format contains conflicting explicit timezone markers".to_string(),
                );
            }
        }
    }
    Ok(resolved)
}

/// Classifies a timezone text extracted directly from a timestamp value (inline
/// leading/trailing segment, attached suffix, or separate timezone column) using
/// the exact same atomic offset-unit parser and fail-closed classifier used for
/// format segments, without skipping any non-timezone tokens (such as `PM`/`AM`).
fn classify_value_timezone_segment(raw: &str) -> ClassifiedTimezoneToken {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ClassifiedTimezoneToken::Unrecognized {
            reason: "empty timezone".to_string(),
        };
    }
    let mut found = Vec::new();
    if let Err(reason) = collect_segment_timezones(trimmed, false, false, false, &mut found) {
        return ClassifiedTimezoneToken::Unrecognized { reason };
    }
    match merge_classified_timezones(found) {
        Ok(Some(tz)) => tz,
        Ok(None) => ClassifiedTimezoneToken::Unrecognized {
            reason: format!("unrecognized timezone '{trimmed}'"),
        },
        Err(reason) => ClassifiedTimezoneToken::Unrecognized { reason },
    }
}

fn collect_segment_timezones(
    segment: &str,
    allow_format_separators: bool,
    between_specifiers: bool,
    after_second: bool,
    out: &mut Vec<ClassifiedTimezoneToken>,
) -> Result<(), String> {
    // First split on whitespace / hard list delimiters, while keeping balanced
    // bracketed groups such as `[UTC - 0800]:` or `(GMT + 05:30):` intact as one unit.
    let raw_pieces = split_segment_pieces_preserving_brackets(segment);
    if raw_pieces.is_empty() {
        return Ok(());
    }

    // Reconstruct atomic offset units (`[UTC|GMT]? [+/-] [digits]` even when spaces
    // separated prefix, sign, and digits in the format or input).
    let mut i = 0;
    while i < raw_pieces.len() {
        let piece = &raw_pieces[i];

        // Case A: `[UTC|GMT]` followed by `[+/-] [rest]` or `[±rest]` -> one offset unit.
        let piece_norm = normalize_timezone_token(piece);
        if (piece_norm.eq_ignore_ascii_case("UTC") || piece_norm.eq_ignore_ascii_case("GMT"))
            && i + 1 < raw_pieces.len()
        {
            let next_norm = normalize_timezone_token(&raw_pieces[i + 1]);
            if (next_norm == "+" || next_norm == "-") && i + 2 < raw_pieces.len() {
                let merged = format!(
                    "{piece_norm}{next_norm}{}",
                    normalize_timezone_token(&raw_pieces[i + 2])
                );
                i += 3;
                match classify_timezone_token(&merged) {
                    ClassifiedTimezoneToken::Unrecognized { reason } => return Err(reason),
                    classified => out.push(classified),
                }
                continue;
            }
            if next_norm.starts_with(['+', '-']) {
                let merged = format!("{piece_norm}{next_norm}");
                i += 2;
                match classify_timezone_token(&merged) {
                    ClassifiedTimezoneToken::Unrecognized { reason } => return Err(reason),
                    classified => out.push(classified),
                }
                continue;
            }
        }

        // Case B: `UTC-` / `GMT+` followed by digits -> one offset unit.
        // Compare on raw bytes (`as_bytes()`) so multi-byte UTF-8 tokens such as `"ÅÅ"`
        // can never panic on non-character-boundary slicing.
        let piece_norm_bytes = piece_norm.as_bytes();
        if piece_norm_bytes.len() == 4
            && (piece_norm_bytes[..3].eq_ignore_ascii_case(b"UTC")
                || piece_norm_bytes[..3].eq_ignore_ascii_case(b"GMT"))
            && matches!(piece_norm_bytes[3], b'+' | b'-')
            && i + 1 < raw_pieces.len()
        {
            let merged = format!(
                "{piece_norm}{}",
                normalize_timezone_token(&raw_pieces[i + 1])
            );
            i += 2;
            match classify_timezone_token(&merged) {
                ClassifiedTimezoneToken::Unrecognized { reason } => return Err(reason),
                classified => out.push(classified),
            }
            continue;
        }

        // Case C: standalone `+` or `-` followed by another token (e.g. `- 0800`, `+ 05:30`)
        // -> one signed offset unit (never discard the sign or digits).
        if (piece == "+" || piece == "-") && i + 1 < raw_pieces.len() {
            let merged = format!("{piece}{}", normalize_timezone_token(&raw_pieces[i + 1]));
            i += 2;
            match classify_timezone_token(&merged) {
                ClassifiedTimezoneToken::Unrecognized { reason } => return Err(reason),
                classified => out.push(classified),
            }
            continue;
        }

        i += 1;

        if allow_format_separators
            && is_non_timezone_format_literal(
                piece,
                between_specifiers && raw_pieces.len() == 1,
                after_second,
            )
        {
            continue;
        }

        // Strip a leading subsecond literal prefix such as `.000` from `.000Z` /
        // `.000+05:30` / `.000GMT+05:30` when immediately following seconds in a format.
        let candidate = if allow_format_separators && after_second {
            strip_leading_subsecond_literal(piece).unwrap_or(piece)
        } else {
            piece
        };
        if allow_format_separators && is_non_timezone_format_literal(candidate, false, after_second)
        {
            continue;
        }

        match classify_timezone_token(candidate) {
            ClassifiedTimezoneToken::Unrecognized { reason } => return Err(reason),
            classified => out.push(classified),
        }
    }

    Ok(())
}

/// Splits a segment on whitespace and `,` / `;` / `|` delimiters without breaking
/// apart balanced bracketed groups such as `[UTC - 0800]:` or `(GMT + 05:30):`.
fn split_segment_pieces_preserving_brackets(segment: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut angle_depth = 0usize;

    for ch in segment.chars() {
        let inside_wrapper =
            paren_depth > 0 || bracket_depth > 0 || brace_depth > 0 || angle_depth > 0;
        if !inside_wrapper && (ch.is_whitespace() || matches!(ch, ',' | ';' | '|')) {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                pieces.push(trimmed.to_string());
            }
            current.clear();
            continue;
        }
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            _ => {}
        }
        current.push(ch);
    }

    let trimmed = current.trim();
    if !trimmed.is_empty() {
        pieces.push(trimmed.to_string());
    }
    pieces
}

/// Returns true ONLY for strictly non-timezone structural formatting tokens inside
/// a `strftime` pattern:
/// - date/time separator punctuation (`/` `:` `.` `,` `;` `|` `_`, or a sole `-` directly
///   between two numeric date/time specifiers such as `%Y-%m`),
/// - fractional-second literals immediately after `%S` (`.000` / `,000`),
/// - ISO `T`/`t` separator directly between date and time specifiers,
/// - exact lowercase prose connectors `at` / `on` directly between specifiers.
///
/// `AM`/`PM` (which must be parsed via `%p`/`%P` so 12-hour conversion is applied),
/// bare unsigned digits (like `0800`), standalone `+`/`-` signs outside a sole date
/// separator, and all unrecognized markers return `false` so they fail closed.
fn is_non_timezone_format_literal(
    piece: &str,
    is_sole_between_specifiers: bool,
    after_second: bool,
) -> bool {
    if piece.is_empty() {
        return true;
    }
    if piece == "-" {
        return is_sole_between_specifiers;
    }
    if piece
        .bytes()
        .all(|b| matches!(b, b'/' | b'.' | b':' | b',' | b';' | b'|' | b'_'))
    {
        return true;
    }
    if after_second
        && piece.len() >= 2
        && matches!(piece.as_bytes()[0], b'.' | b',')
        && piece.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        return true;
    }
    if is_sole_between_specifiers && piece.eq_ignore_ascii_case("T") {
        return true;
    }
    is_sole_between_specifiers && matches!(piece, "at" | "on")
}

/// Strips a leading literal subsecond prefix like `.000` from `.000Z` or `.000+05:30`.
fn strip_leading_subsecond_literal(piece: &str) -> Option<&str> {
    let bytes = piece.as_bytes();
    if bytes.len() < 2 || !matches!(bytes[0], b'.' | b',') {
        return None;
    }
    let mut idx = 1;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if idx > 1 && idx < bytes.len() {
        Some(&piece[idx..])
    } else {
        None
    }
}

/// Normalizes outer punctuation and balanced bracket/parenthesis wrappers around
/// a timezone marker in a fixpoint loop (for example `[CST]:` -> `CST`,
/// `(UTC):` -> `UTC`, `([GMT+05:30]):` -> `GMT+05:30`), without altering signs
/// (`+`, `-`) or IANA slashes (`/`), and without unwrapping unbalanced brackets.
fn normalize_timezone_token(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        let prev = s;
        s = s.trim_matches(|c: char| matches!(c, ',' | ';' | '|' | ':'));
        s = s.trim_end_matches('.');
        s = s.trim();
        if let Some(inner) = s
            .strip_prefix('(')
            .and_then(|x| x.strip_suffix(')'))
            .or_else(|| s.strip_prefix('[').and_then(|x| x.strip_suffix(']')))
            .or_else(|| s.strip_prefix('{').and_then(|x| x.strip_suffix('}')))
            .or_else(|| s.strip_prefix('<').and_then(|x| x.strip_suffix('>')))
        {
            s = inner.trim();
        }
        if s == prev {
            break;
        }
    }
    s
}

/// Shared fail-closed timezone token classifier used for both timestamp values
/// (inline tokens, attached suffixes, timezone columns) and `strftime` format
/// literal segments.
fn classify_timezone_token(raw: &str) -> ClassifiedTimezoneToken {
    let token = normalize_timezone_token(raw);
    if token.is_empty() {
        return ClassifiedTimezoneToken::Unrecognized {
            reason: format!("unrecognized timezone '{}'", raw.trim()),
        };
    }

    match parse_timestamp_offset_token(token) {
        Ok(Some(offset)) => return ClassifiedTimezoneToken::ExplicitOffset(offset),
        Ok(None) => {}
        Err(reason) => return ClassifiedTimezoneToken::Unrecognized { reason },
    }

    if token.contains('/') {
        return match Tz::from_str(token) {
            Ok(tz) => ClassifiedTimezoneToken::Iana(tz),
            Err(_) => ClassifiedTimezoneToken::Unrecognized {
                reason: format!("unrecognized IANA timezone '{token}'"),
            },
        };
    }

    let upper = token.to_ascii_uppercase();
    if is_valid_timezone_abbreviation(&upper) {
        return ClassifiedTimezoneToken::Abbreviation(upper);
    }

    ClassifiedTimezoneToken::Unrecognized {
        reason: format!("unrecognized timezone '{token}'"),
    }
}

/// Parses an explicit UTC designator (`Z`, `UTC`, `GMT`) or signed numeric UTC
/// offset (`±H`, `±HH`, `±H:MM`, `±HH:MM`, `±HHMM`, `±H:MM:SS`, `±HH:MM:SS`,
/// `±HHMMSS`, optionally prefixed with `UTC` or `GMT`, including RFC 3339 `-00:00`).
///
/// Returns `Ok(Some(offset))` for valid explicit offsets, `Ok(None)` when the
/// token is not an offset expression, and `Err(reason)` when the token has offset
/// syntax (sign or `UTC`/`GMT` + sign) but is malformed or out of range.
fn parse_timestamp_offset_token(token: &str) -> Result<Option<FixedOffset>, String> {
    let trimmed = token.trim();
    if trimmed.eq_ignore_ascii_case("Z")
        || trimmed.eq_ignore_ascii_case("UTC")
        || trimmed.eq_ignore_ascii_case("GMT")
    {
        return Ok(FixedOffset::east_opt(0));
    }
    if !trimmed.is_ascii() {
        return Ok(None);
    }

    let offset_part = if trimmed.len() >= 4
        && (trimmed[..3].eq_ignore_ascii_case("UTC") || trimmed[..3].eq_ignore_ascii_case("GMT"))
    {
        let after_prefix = trimmed[3..].trim_start();
        if matches!(after_prefix.as_bytes().first(), Some(b'+' | b'-')) {
            after_prefix
        } else {
            return Ok(None);
        }
    } else if matches!(trimmed.as_bytes().first(), Some(b'+' | b'-')) {
        trimmed
    } else {
        return Ok(None);
    };

    let bytes = offset_part.as_bytes();
    let sign = bytes[0];
    let rest = offset_part[1..].trim_start();
    if rest.is_empty() {
        return Err(format!("invalid UTC offset '{trimmed}'"));
    }

    let (hour_str, min_str, sec_str) = if rest.contains(':') {
        let mut parts = rest.split(':');
        let h = parts.next().unwrap_or("");
        let m = parts.next().unwrap_or("");
        let s = parts.next();
        if parts.next().is_some()
            || !(1..=2).contains(&h.len())
            || m.len() != 2
            || s.is_some_and(|sec| sec.len() != 2)
        {
            return Err(format!("invalid UTC offset '{trimmed}'"));
        }
        (h, m, s.unwrap_or("00"))
    } else {
        match rest.len() {
            6 => (&rest[0..2], &rest[2..4], &rest[4..6]),
            4 => (&rest[0..2], &rest[2..4], "00"),
            2 => (&rest[0..2], "00", "00"),
            1 => (&rest[0..1], "00", "00"),
            _ => return Err(format!("invalid UTC offset '{trimmed}'")),
        }
    };

    if !hour_str.bytes().all(|b| b.is_ascii_digit())
        || !min_str.bytes().all(|b| b.is_ascii_digit())
        || !sec_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(format!("invalid UTC offset '{trimmed}'"));
    }

    let hours: i32 = hour_str
        .parse()
        .map_err(|_| format!("invalid UTC offset '{trimmed}'"))?;
    let minutes: i32 = min_str
        .parse()
        .map_err(|_| format!("invalid UTC offset '{trimmed}'"))?;
    let seconds: i32 = sec_str
        .parse()
        .map_err(|_| format!("invalid UTC offset '{trimmed}'"))?;
    if hours > 23 || minutes > 59 || seconds > 59 {
        return Err(format!("UTC offset '{trimmed}' is out of range"));
    }

    let total_secs = hours * 3_600 + minutes * 60 + seconds;
    let offset = if total_secs == 0 {
        // Both `+00:00` and RFC 3339 `-00:00` denote the UTC instant (offset 0).
        FixedOffset::east_opt(0)
    } else if sign == b'+' {
        FixedOffset::east_opt(total_secs)
    } else {
        FixedOffset::west_opt(total_secs)
    };
    offset
        .map(Some)
        .ok_or_else(|| format!("UTC offset '{trimmed}' is out of range"))
}

/// Returns true when `token` has the syntactic form of a timezone abbreviation
/// (2 to 5 ASCII letters, excluding 12-hour clock markers `AM` / `PM`).
fn is_valid_timezone_abbreviation(token: &str) -> bool {
    let bytes = token.as_bytes();
    if !(2..=5).contains(&bytes.len()) {
        return false;
    }
    if !bytes.iter().all(u8::is_ascii_alphabetic) {
        return false;
    }
    !token.eq_ignore_ascii_case("AM") && !token.eq_ignore_ascii_case("PM")
}

/// Yields `(prefix, suffix)` split candidates from right to left (longest datetime
/// prefix first) where an attached non-whitespace timezone/offset marker begins
/// directly after a time digit (e.g. `2026-01-01T10:00:00Z`, `...+05:30`,
/// `...GMT+05:30`, `...UTC+5:30`, `...(UTC):`, `...[CST]:`).
fn attached_trailing_marker_candidates(input: &str) -> Vec<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    for i in (1..bytes.len()).rev() {
        if !input.is_char_boundary(i) {
            continue;
        }
        let prev = bytes[i - 1];
        let next = bytes[i];
        if prev.is_ascii_digit()
            && (matches!(next, b'+' | b'-' | b'(' | b'[' | b'{' | b'<')
                || next.is_ascii_alphabetic())
        {
            out.push((&input[..i], &input[i..]));
        }
    }
    out
}

/// Yields `(date_part, tz_segment)` split candidates at whitespace boundaries
/// (trailing suffixes longest-date-first, then leading prefixes longest-date-first)
/// so multi-token offset units such as `"UTC - 0800"` or `"- 0800"` are preserved
/// intact when classifying inline timestamp markers.
fn whitespace_timezone_split_candidates(input: &str) -> Vec<(&str, &str)> {
    let mut split_positions = Vec::new();
    let mut in_ws = false;
    for (idx, ch) in input.char_indices() {
        if ch.is_whitespace() {
            if !in_ws {
                split_positions.push(idx);
                in_ws = true;
            }
        } else {
            in_ws = false;
        }
    }

    let mut candidates = Vec::new();
    // Trailing timezone segments (right-to-left: longest date prefix first).
    for &idx in split_positions.iter().rev() {
        let prefix = input[..idx].trim_end();
        let suffix = input[idx..].trim_start();
        if !prefix.is_empty()
            && !suffix.is_empty()
            && !suffix.eq_ignore_ascii_case("AM")
            && !suffix.eq_ignore_ascii_case("PM")
        {
            candidates.push((prefix, suffix));
        }
    }
    // Leading timezone segments (left-to-right: shortest leading tz / longest date suffix first).
    for &idx in &split_positions {
        let leading = input[..idx].trim_end();
        let rest = input[idx..].trim_start();
        if !leading.is_empty()
            && !rest.is_empty()
            && !leading.eq_ignore_ascii_case("AM")
            && !leading.eq_ignore_ascii_case("PM")
        {
            candidates.push((rest, leading));
        }
    }
    candidates
}

fn apply_timezone_to_naive(
    naive: NaiveDateTime,
    raw_value: &str,
    explicit_tz_token: Option<&str>,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    // Determine effective timezone source:
    // 1. Per-row inline or timezone-column token (if present)
    // 2. User-provided timezoneOverride in preview options
    // 3. Mapping profile's configured timezone (Iana / FixedOffset / RequireExplicit)
    if let Some(token) = explicit_tz_token {
        return apply_classified_timezone(
            naive,
            raw_value,
            classify_value_timezone_segment(token),
            line_number,
            field_name,
            ctx,
        );
    }

    if let Some(override_tz) = ctx.timezone_override {
        return localize_naive_in_resolved_tz(
            naive,
            raw_value,
            override_tz,
            line_number,
            field_name,
            ctx,
        );
    }

    match &ctx.config.timezone {
        TimezoneConfig::RequireExplicit => TimestampOutcome::NeedsMissingTimezone {
            raw_value: raw_value.to_string(),
        },
        TimezoneConfig::Iana { timezone } => match Tz::from_str(timezone.trim()) {
            Ok(tz) => localize_naive_in_resolved_tz(
                naive,
                raw_value,
                ResolvedTimezone::Iana(tz),
                line_number,
                field_name,
                ctx,
            ),
            Err(_) => TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason: format!("mapping timezone '{timezone}' is not a valid IANA timezone"),
            },
        },
        TimezoneConfig::FixedOffset { offset } => match parse_fixed_utc_offset(offset.trim()) {
            Ok(fixed) => localize_naive_in_resolved_tz(
                naive,
                raw_value,
                ResolvedTimezone::Fixed(fixed),
                line_number,
                field_name,
                ctx,
            ),
            Err(reason) => TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason,
            },
        },
    }
}

fn apply_classified_timezone(
    naive: NaiveDateTime,
    raw_value: &str,
    classified: ClassifiedTimezoneToken,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    match classified {
        ClassifiedTimezoneToken::ExplicitOffset(fixed) => localize_naive_in_resolved_tz(
            naive,
            raw_value,
            ResolvedTimezone::Fixed(fixed),
            line_number,
            field_name,
            ctx,
        ),
        ClassifiedTimezoneToken::Iana(tz) => localize_naive_in_resolved_tz(
            naive,
            raw_value,
            ResolvedTimezone::Iana(tz),
            line_number,
            field_name,
            ctx,
        ),
        ClassifiedTimezoneToken::Abbreviation(upper) => {
            if let Some(resolved_tz) = ctx.abbreviation_resolutions.get(&upper) {
                return localize_naive_in_resolved_tz(
                    naive,
                    raw_value,
                    *resolved_tz,
                    line_number,
                    field_name,
                    ctx,
                );
            }
            let candidates =
                lookup_ambiguous_abbreviation(&upper).unwrap_or_else(common_timezone_candidates);
            TimestampOutcome::NeedsAbbreviation {
                abbreviation: upper,
                candidates,
                raw_value: raw_value.to_string(),
            }
        }
        ClassifiedTimezoneToken::Unrecognized { reason } => TimestampOutcome::Rejected {
            raw_value: raw_value.to_string(),
            reason,
        },
    }
}

fn localize_naive_in_resolved_tz(
    naive: NaiveDateTime,
    raw_value: &str,
    tz: ResolvedTimezone,
    line_number: u64,
    field_name: &str,
    ctx: &TimestampResolverContext<'_>,
) -> TimestampOutcome {
    match tz {
        ResolvedTimezone::Fixed(offset) => match offset.from_local_datetime(&naive) {
            LocalResult::Single(dt) => match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
                Ok(ts) => TimestampOutcome::Resolved(ts),
                Err(reason) => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                },
            },
            _ => TimestampOutcome::Rejected {
                raw_value: raw_value.to_string(),
                reason: "timestamp outside supported range".to_string(),
            },
        },
        ResolvedTimezone::Iana(iana_tz) => match iana_tz.from_local_datetime(&naive) {
            LocalResult::Single(dt) => match chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)) {
                Ok(ts) => TimestampOutcome::Resolved(ts),
                Err(reason) => TimestampOutcome::Rejected {
                    raw_value: raw_value.to_string(),
                    reason,
                },
            },
            LocalResult::Ambiguous(earliest, latest) => {
                let question_id = format!("dst-fold:line-{line_number}:{field_name}");
                let choice = ctx.dst_resolutions.get(&question_id).copied().or_else(|| {
                    ctx.default_dst_fold_choice.map(|c| match c {
                        DstFoldChoice::Earlier => DstResolutionChoice::Earlier,
                        DstFoldChoice::Later => DstResolutionChoice::Later,
                    })
                });

                match choice {
                    Some(DstResolutionChoice::Earlier) => {
                        match chrono_utc_to_filljournal_ts(earliest.with_timezone(&Utc)) {
                            Ok(ts) => TimestampOutcome::Resolved(ts),
                            Err(reason) => TimestampOutcome::Rejected {
                                raw_value: raw_value.to_string(),
                                reason,
                            },
                        }
                    }
                    Some(DstResolutionChoice::Later) => {
                        match chrono_utc_to_filljournal_ts(latest.with_timezone(&Utc)) {
                            Ok(ts) => TimestampOutcome::Resolved(ts),
                            Err(reason) => TimestampOutcome::Rejected {
                                raw_value: raw_value.to_string(),
                                reason,
                            },
                        }
                    }
                    Some(DstResolutionChoice::RejectRow) => TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason: format!(
                            "row rejected by user for ambiguous DST fall-back transition ({question_id})"
                        ),
                    },
                    Some(
                        DstResolutionChoice::PreTransitionOffset
                        | DstResolutionChoice::PostTransitionOffset,
                    ) => TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason: format!(
                            "invalid DST resolution choice for fall-back fold '{question_id}' (expected 'earlier', 'later', or 'rejectRow')"
                        ),
                    },
                    None => {
                        let early_utc = chrono_utc_to_filljournal_ts(earliest.with_timezone(&Utc))
                            .map(|ts| ts.to_string())
                            .ok();
                        let late_utc = chrono_utc_to_filljournal_ts(latest.with_timezone(&Utc))
                            .map(|ts| ts.to_string())
                            .ok();
                        let early_offset = format_fixed_offset(earliest.offset().fix());
                        let late_offset = format_fixed_offset(latest.offset().fix());
                        let early_abbr = earliest.format("%Z").to_string();
                        let late_abbr = latest.format("%Z").to_string();

                        TimestampOutcome::NeedsDstFold {
                            question_id,
                            timezone: iana_tz.name().to_string(),
                            raw_value: raw_value.to_string(),
                            options: vec![
                                DstTransitionOption {
                                    choice: DstResolutionChoice::Earlier,
                                    label: format!(
                                        "Earlier occurrence ({early_abbr} {early_offset} -> {})",
                                        early_utc.as_deref().unwrap_or("out-of-range")
                                    ),
                                    offset: early_offset,
                                    abbreviation: early_abbr,
                                    timestamp_utc: early_utc,
                                },
                                DstTransitionOption {
                                    choice: DstResolutionChoice::Later,
                                    label: format!(
                                        "Later occurrence ({late_abbr} {late_offset} -> {})",
                                        late_utc.as_deref().unwrap_or("out-of-range")
                                    ),
                                    offset: late_offset,
                                    abbreviation: late_abbr,
                                    timestamp_utc: late_utc,
                                },
                                DstTransitionOption {
                                    choice: DstResolutionChoice::RejectRow,
                                    label: "Reject / skip this row".to_string(),
                                    offset: String::new(),
                                    abbreviation: String::new(),
                                    timestamp_utc: None,
                                },
                            ],
                        }
                    }
                }
            }
            LocalResult::None => {
                let question_id = format!("dst-gap:line-{line_number}:{field_name}");
                let Some((pre_offset, pre_abbr, post_offset, post_abbr)) =
                    find_dst_gap_boundary_offsets(iana_tz, naive)
                else {
                    return TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason: format!(
                            "local time '{raw_value}' does not exist in timezone '{}'",
                            iana_tz.name()
                        ),
                    };
                };

                let pre_utc = pre_offset
                    .from_local_datetime(&naive)
                    .single()
                    .and_then(|dt| chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)).ok());
                let post_utc = post_offset
                    .from_local_datetime(&naive)
                    .single()
                    .and_then(|dt| chrono_utc_to_filljournal_ts(dt.with_timezone(&Utc)).ok());

                match ctx.dst_resolutions.get(&question_id).copied() {
                    Some(DstResolutionChoice::PreTransitionOffset) => match pre_utc {
                        Some(ts) => TimestampOutcome::Resolved(ts),
                        None => TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: "resolved pre-transition timestamp out of range".to_string(),
                        },
                    },
                    Some(DstResolutionChoice::PostTransitionOffset) => match post_utc {
                        Some(ts) => TimestampOutcome::Resolved(ts),
                        None => TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: "resolved post-transition timestamp out of range".to_string(),
                        },
                    },
                    Some(DstResolutionChoice::RejectRow) => TimestampOutcome::Rejected {
                        raw_value: raw_value.to_string(),
                        reason: format!(
                            "row rejected by user for non-existent DST spring-forward time ({question_id})"
                        ),
                    },
                    Some(DstResolutionChoice::Earlier | DstResolutionChoice::Later) => {
                        TimestampOutcome::Rejected {
                            raw_value: raw_value.to_string(),
                            reason: format!(
                                "invalid DST resolution choice for spring-forward gap '{question_id}' (expected 'preTransitionOffset', 'postTransitionOffset', or 'rejectRow')"
                            ),
                        }
                    }
                    None => {
                        let pre_offset_str = format_fixed_offset(pre_offset);
                        let post_offset_str = format_fixed_offset(post_offset);
                        let pre_utc_str = pre_utc.map(|ts| ts.to_string());
                        let post_utc_str = post_utc.map(|ts| ts.to_string());

                        TimestampOutcome::NeedsDstGap {
                            question_id,
                            timezone: iana_tz.name().to_string(),
                            raw_value: raw_value.to_string(),
                            options: vec![
                                DstTransitionOption {
                                    choice: DstResolutionChoice::PreTransitionOffset,
                                    label: format!(
                                        "Use pre-transition offset ({pre_abbr} {pre_offset_str} -> {})",
                                        pre_utc_str.as_deref().unwrap_or("out-of-range")
                                    ),
                                    offset: pre_offset_str,
                                    abbreviation: pre_abbr,
                                    timestamp_utc: pre_utc_str,
                                },
                                DstTransitionOption {
                                    choice: DstResolutionChoice::PostTransitionOffset,
                                    label: format!(
                                        "Use post-transition offset ({post_abbr} {post_offset_str} -> {})",
                                        post_utc_str.as_deref().unwrap_or("out-of-range")
                                    ),
                                    offset: post_offset_str,
                                    abbreviation: post_abbr,
                                    timestamp_utc: post_utc_str,
                                },
                                DstTransitionOption {
                                    choice: DstResolutionChoice::RejectRow,
                                    label: "Reject / skip this row".to_string(),
                                    offset: String::new(),
                                    abbreviation: String::new(),
                                    timestamp_utc: None,
                                },
                            ],
                        }
                    }
                }
            }
        },
    }
}

fn find_dst_gap_boundary_offsets(
    tz: Tz,
    naive: NaiveDateTime,
) -> Option<(FixedOffset, String, FixedOffset, String)> {
    let mut pre = None;
    for hours in 1..=24 {
        let probe = naive - Duration::hours(hours);
        match tz.from_local_datetime(&probe) {
            LocalResult::Single(dt) => {
                pre = Some((dt.offset().fix(), dt.format("%Z").to_string()));
                break;
            }
            LocalResult::Ambiguous(early, _) => {
                pre = Some((early.offset().fix(), early.format("%Z").to_string()));
                break;
            }
            LocalResult::None => continue,
        }
    }

    let mut post = None;
    for hours in 1..=24 {
        let probe = naive + Duration::hours(hours);
        match tz.from_local_datetime(&probe) {
            LocalResult::Single(dt) => {
                post = Some((dt.offset().fix(), dt.format("%Z").to_string()));
                break;
            }
            LocalResult::Ambiguous(_, late) => {
                post = Some((late.offset().fix(), late.format("%Z").to_string()));
                break;
            }
            LocalResult::None => continue,
        }
    }

    let (pre_offset, pre_abbr) = pre?;
    let (post_offset, post_abbr) = post?;
    Some((pre_offset, pre_abbr, post_offset, post_abbr))
}

fn format_fixed_offset(offset: FixedOffset) -> String {
    let total_secs = offset.local_minus_utc();
    let sign = if total_secs >= 0 { '+' } else { '-' };
    let abs = total_secs.abs();
    let hours = abs / 3_600;
    let minutes = (abs % 3_600) / 60;
    format!("{sign}{hours:02}:{minutes:02}")
}

fn chrono_utc_to_filljournal_ts(dt: DateTime<Utc>) -> Result<UtcTimestamp, String> {
    let subsec = dt.timestamp_subsec_nanos();
    if subsec >= 1_000_000_000 {
        return Err("leap-second timestamps (second 60) are not supported".to_string());
    }
    let nanos = i128::from(dt.timestamp()) * 1_000_000_000 + i128::from(subsec);
    UtcTimestamp::from_unix_nanos(nanos).map_err(|err| err.to_string())
}

/// Returns candidate IANA / fixed timezone choices for known ambiguous or
/// non-IANA regional timezone abbreviations.
pub fn lookup_ambiguous_abbreviation(upper_abbr: &str) -> Option<Vec<TimezoneCandidate>> {
    let entries: &[(&str, &str)] = match upper_abbr {
        "CST" => &[
            (
                "America/Chicago",
                "America/Chicago (US Central, UTC-06:00/-05:00)",
            ),
            ("Asia/Shanghai", "Asia/Shanghai (China Standard, UTC+08:00)"),
            ("America/Havana", "America/Havana (Cuba, UTC-05:00/-04:00)"),
        ],
        "CDT" => &[
            (
                "America/Chicago",
                "America/Chicago (US Central, UTC-06:00/-05:00)",
            ),
            ("America/Havana", "America/Havana (Cuba, UTC-05:00/-04:00)"),
        ],
        "EST" => &[
            (
                "America/New_York",
                "America/New_York (US Eastern, UTC-05:00/-04:00)",
            ),
            (
                "Australia/Sydney",
                "Australia/Sydney (Australian Eastern, UTC+10:00/+11:00)",
            ),
            ("-05:00", "Fixed UTC-05:00 (no DST)"),
        ],
        "EDT" => &[
            (
                "America/New_York",
                "America/New_York (US Eastern, UTC-05:00/-04:00)",
            ),
            (
                "Australia/Sydney",
                "Australia/Sydney (Australian Eastern, UTC+10:00/+11:00)",
            ),
            ("-04:00", "Fixed UTC-04:00 (no DST)"),
        ],
        "PST" => &[
            (
                "America/Los_Angeles",
                "America/Los_Angeles (US Pacific, UTC-08:00/-07:00)",
            ),
            (
                "Asia/Manila",
                "Asia/Manila (Philippine Standard, UTC+08:00)",
            ),
        ],
        "PDT" => &[
            (
                "America/Los_Angeles",
                "America/Los_Angeles (US Pacific, UTC-08:00/-07:00)",
            ),
            ("-07:00", "Fixed UTC-07:00 (no DST)"),
        ],
        "MST" => &[
            (
                "America/Denver",
                "America/Denver (US Mountain, UTC-07:00/-06:00)",
            ),
            (
                "America/Phoenix",
                "America/Phoenix (Arizona, UTC-07:00 no DST)",
            ),
            (
                "Asia/Kuala_Lumpur",
                "Asia/Kuala_Lumpur (Malaysia, UTC+08:00)",
            ),
        ],
        "MDT" => &[
            (
                "America/Denver",
                "America/Denver (US Mountain, UTC-07:00/-06:00)",
            ),
            ("-06:00", "Fixed UTC-06:00 (no DST)"),
        ],
        "IST" => &[
            ("Asia/Kolkata", "Asia/Kolkata (India Standard, UTC+05:30)"),
            (
                "Europe/Dublin",
                "Europe/Dublin (Irish Standard, UTC+00:00/+01:00)",
            ),
            (
                "Asia/Jerusalem",
                "Asia/Jerusalem (Israel Standard, UTC+02:00/+03:00)",
            ),
        ],
        "BST" => &[
            (
                "Europe/London",
                "Europe/London (British Summer, UTC+00:00/+01:00)",
            ),
            ("Asia/Dhaka", "Asia/Dhaka (Bangladesh Standard, UTC+06:00)"),
        ],
        "AMT" => &[
            ("Asia/Yerevan", "Asia/Yerevan (Armenia Time, UTC+04:00)"),
            ("America/Manaus", "America/Manaus (Amazon Time, UTC-04:00)"),
        ],
        "AST" | "ADT" => &[
            (
                "America/Halifax",
                "America/Halifax (Atlantic, UTC-04:00/-03:00)",
            ),
            ("Asia/Riyadh", "Asia/Riyadh (Arabia Standard, UTC+03:00)"),
        ],
        "GST" => &[
            ("Asia/Dubai", "Asia/Dubai (Gulf Standard, UTC+04:00)"),
            (
                "Atlantic/South_Georgia",
                "Atlantic/South_Georgia (South Georgia, UTC-02:00)",
            ),
        ],
        "CAT" => &[("Africa/Harare", "Africa/Harare (Central Africa, UTC+02:00)")],
        "WAT" => &[("Africa/Lagos", "Africa/Lagos (West Africa, UTC+01:00)")],
        "EAT" => &[("Africa/Nairobi", "Africa/Nairobi (East Africa, UTC+03:00)")],
        "SGT" => &[("Asia/Singapore", "Asia/Singapore (Singapore, UTC+08:00)")],
        "HKT" => &[("Asia/Hong_Kong", "Asia/Hong_Kong (Hong Kong, UTC+08:00)")],
        "JST" => &[("Asia/Tokyo", "Asia/Tokyo (Japan Standard, UTC+09:00)")],
        "KST" => &[("Asia/Seoul", "Asia/Seoul (Korea Standard, UTC+09:00)")],
        "MSK" => &[("Europe/Moscow", "Europe/Moscow (Moscow, UTC+03:00)")],
        "AEST" | "AEDT" => &[
            (
                "Australia/Sydney",
                "Australia/Sydney (Australian Eastern, UTC+10:00/+11:00)",
            ),
            (
                "Australia/Brisbane",
                "Australia/Brisbane (Queensland, UTC+10:00 no DST)",
            ),
        ],
        "ACST" | "ACDT" => &[
            (
                "Australia/Adelaide",
                "Australia/Adelaide (Australian Central, UTC+09:30/+10:30)",
            ),
            (
                "Australia/Darwin",
                "Australia/Darwin (Northern Territory, UTC+09:30 no DST)",
            ),
        ],
        "AWST" => &[(
            "Australia/Perth",
            "Australia/Perth (Australian Western, UTC+08:00)",
        )],
        "NZST" | "NZDT" => &[(
            "Pacific/Auckland",
            "Pacific/Auckland (New Zealand, UTC+12:00/+13:00)",
        )],
        "CET" | "CEST" => &[
            (
                "Europe/Berlin",
                "Europe/Berlin (Central European, UTC+01:00/+02:00)",
            ),
            (
                "Europe/Paris",
                "Europe/Paris (Central European, UTC+01:00/+02:00)",
            ),
            ("Africa/Algiers", "Africa/Algiers (UTC+01:00 no DST)"),
        ],
        "EET" | "EEST" => &[
            (
                "Europe/Helsinki",
                "Europe/Helsinki (Eastern European, UTC+02:00/+03:00)",
            ),
            (
                "Europe/Athens",
                "Europe/Athens (Eastern European, UTC+02:00/+03:00)",
            ),
            ("Africa/Cairo", "Africa/Cairo (Egypt)"),
        ],
        "WET" | "WEST" => &[
            ("Europe/London", "Europe/London (UK, UTC+00:00/+01:00)"),
            (
                "Europe/Lisbon",
                "Europe/Lisbon (Portugal, UTC+00:00/+01:00)",
            ),
        ],
        "ET" => &[
            ("America/New_York", "America/New_York (US Eastern)"),
            ("-05:00", "Fixed UTC-05:00 (EST)"),
            ("-04:00", "Fixed UTC-04:00 (EDT)"),
        ],
        "CT" => &[
            ("America/Chicago", "America/Chicago (US Central)"),
            ("-06:00", "Fixed UTC-06:00 (CST)"),
            ("-05:00", "Fixed UTC-05:00 (CDT)"),
        ],
        "MT" => &[
            ("America/Denver", "America/Denver (US Mountain)"),
            ("America/Phoenix", "America/Phoenix (Arizona, no DST)"),
        ],
        "PT" => &[
            ("America/Los_Angeles", "America/Los_Angeles (US Pacific)"),
            ("-08:00", "Fixed UTC-08:00 (PST)"),
            ("-07:00", "Fixed UTC-07:00 (PDT)"),
        ],
        _ => return None,
    };

    Some(
        entries
            .iter()
            .map(|(value, label)| TimezoneCandidate {
                value: (*value).to_string(),
                label: (*label).to_string(),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ny_config() -> TimestampConfig {
        TimestampConfig {
            formats: vec!["%Y-%m-%d %H:%M:%S".to_string()],
            timezone: TimezoneConfig::Iana {
                timezone: "America/New_York".to_string(),
            },
        }
    }

    #[test]
    fn detects_and_resolves_dst_fall_back_fold() {
        let cfg = ny_config();
        let empty_abbrevs = BTreeMap::new();
        let empty_dst = BTreeMap::new();
        let ctx = TimestampResolverContext {
            config: &cfg,
            timezone_override: None,
            abbreviation_resolutions: &empty_abbrevs,
            dst_resolutions: &empty_dst,
            default_dst_fold_choice: None,
        };

        let outcome = resolve_timestamp("2026-11-01 01:30:00", None, 3, "timestamp", &ctx);
        match outcome {
            TimestampOutcome::NeedsDstFold {
                question_id,
                timezone,
                options,
                ..
            } => {
                assert_eq!(question_id, "dst-fold:line-3:timestamp");
                assert_eq!(timezone, "America/New_York");
                assert_eq!(options[0].choice, DstResolutionChoice::Earlier);
                assert_eq!(
                    options[0].timestamp_utc.as_deref(),
                    Some("2026-11-01T05:30:00Z")
                );
                assert_eq!(options[1].choice, DstResolutionChoice::Later);
                assert_eq!(
                    options[1].timestamp_utc.as_deref(),
                    Some("2026-11-01T06:30:00Z")
                );
            }
            other => panic!("expected NeedsDstFold, got {other:?}"),
        }

        let mut dst_res = BTreeMap::new();
        dst_res.insert(
            "dst-fold:line-3:timestamp".to_string(),
            DstResolutionChoice::Later,
        );
        let ctx_resolved = TimestampResolverContext {
            config: &cfg,
            timezone_override: None,
            abbreviation_resolutions: &empty_abbrevs,
            dst_resolutions: &dst_res,
            default_dst_fold_choice: None,
        };
        let resolved =
            resolve_timestamp("2026-11-01 01:30:00", None, 3, "timestamp", &ctx_resolved);
        assert_eq!(
            resolved,
            TimestampOutcome::Resolved(
                UtcTimestamp::parse_rfc3339_utc("2026-11-01T06:30:00Z").expect("valid")
            )
        );
    }

    #[test]
    fn detects_and_resolves_dst_spring_forward_gap() {
        let cfg = ny_config();
        let empty_abbrevs = BTreeMap::new();
        let empty_dst = BTreeMap::new();
        let ctx = TimestampResolverContext {
            config: &cfg,
            timezone_override: None,
            abbreviation_resolutions: &empty_abbrevs,
            dst_resolutions: &empty_dst,
            default_dst_fold_choice: None,
        };

        let outcome = resolve_timestamp("2026-03-08 02:30:00", None, 4, "timestamp", &ctx);
        match outcome {
            TimestampOutcome::NeedsDstGap {
                question_id,
                options,
                ..
            } => {
                assert_eq!(question_id, "dst-gap:line-4:timestamp");
                assert_eq!(options[0].choice, DstResolutionChoice::PreTransitionOffset);
                assert_eq!(
                    options[0].timestamp_utc.as_deref(),
                    Some("2026-03-08T07:30:00Z")
                );
                assert_eq!(options[1].choice, DstResolutionChoice::PostTransitionOffset);
                assert_eq!(
                    options[1].timestamp_utc.as_deref(),
                    Some("2026-03-08T06:30:00Z")
                );
            }
            other => panic!("expected NeedsDstGap, got {other:?}"),
        }
    }

    #[test]
    fn detects_ambiguous_timezone_abbreviation_and_resolves_user_answer() {
        let cfg = TimestampConfig {
            formats: vec!["%Y-%m-%d %H:%M:%S".to_string()],
            timezone: TimezoneConfig::RequireExplicit,
        };
        let empty_abbrevs = BTreeMap::new();
        let empty_dst = BTreeMap::new();
        let ctx = TimestampResolverContext {
            config: &cfg,
            timezone_override: None,
            abbreviation_resolutions: &empty_abbrevs,
            dst_resolutions: &empty_dst,
            default_dst_fold_choice: None,
        };

        let outcome = resolve_timestamp("2026-01-05 09:30:00 CST", None, 2, "timestamp", &ctx);
        assert!(matches!(
            outcome,
            TimestampOutcome::NeedsAbbreviation {
                ref abbreviation,
                ..
            } if abbreviation == "CST"
        ));

        let mut abbrevs = BTreeMap::new();
        abbrevs.insert(
            "CST".to_string(),
            ResolvedTimezone::Iana(Tz::America__Chicago),
        );
        let ctx2 = TimestampResolverContext {
            config: &cfg,
            timezone_override: None,
            abbreviation_resolutions: &abbrevs,
            dst_resolutions: &empty_dst,
            default_dst_fold_choice: None,
        };
        let resolved = resolve_timestamp("2026-01-05 09:30:00 CST", None, 2, "timestamp", &ctx2);
        assert_eq!(
            resolved,
            TimestampOutcome::Resolved(
                UtcTimestamp::parse_rfc3339_utc("2026-01-05T15:30:00Z").expect("valid")
            )
        );
    }
}
