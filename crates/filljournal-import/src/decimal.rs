use filljournal_calc::{
    parse_fill_cost, parse_fill_price, parse_fill_quantity, Decimal, MAX_INPUT_SCALE,
};

use crate::mapping::{CompletedTradeCostAllocation, CostSignConvention, NumberFormatConfig};

/// Numeric field category controlling exact bounds and sign rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalFieldKind {
    Quantity,
    Price,
    Cost,
}

/// Parses a localized decimal CSV cell into an exact base-10 [`Decimal`]
/// without ever converting through floating-point (`f32`/`f64`).
///
/// Validates decimal separator, optional thousands grouping (strict 3-digit
/// groups after the leading 1..=3 digit group), optional currency symbols,
/// optional accounting parentheses, cost sign conventions, and all
/// `filljournal-calc` intake bounds and scale limits (`<= MAX_INPUT_SCALE`).
pub fn parse_localized_decimal(
    raw: &str,
    format: &NumberFormatConfig,
    kind: DecimalFieldKind,
) -> Result<Decimal, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("value is empty".to_string());
    }

    let (body_after_parens, paren_negative) = if format.allow_parentheses_negative
        && trimmed.starts_with('(')
        && trimmed.ends_with(')')
        && trimmed.len() >= 2
    {
        (trimmed[1..trimmed.len() - 1].trim(), true)
    } else {
        (trimmed, false)
    };

    let stripped = strip_currency_symbols(body_after_parens, &format.currency_symbols).trim();
    if stripped.is_empty() {
        return Err(format!("invalid decimal '{raw}': missing digits"));
    }

    let (unsigned_text, explicit_sign) = if let Some(rest) = stripped.strip_prefix('-') {
        (rest.trim(), Some('-'))
    } else if let Some(rest) = stripped.strip_prefix('+') {
        (rest.trim(), Some('+'))
    } else {
        (stripped, None)
    };

    if paren_negative && explicit_sign.is_some() {
        return Err(format!(
            "invalid decimal '{raw}': cannot combine parentheses with an explicit sign"
        ));
    }

    // Re-strip currency symbol if it appeared after a leading sign (e.g. "-$1.25").
    let unsigned_body = strip_currency_symbols(unsigned_text, &format.currency_symbols).trim();
    if unsigned_body.is_empty() {
        return Err(format!("invalid decimal '{raw}': missing digits"));
    }

    let is_negative = paren_negative || explicit_sign == Some('-');
    let canonical_unsigned = normalize_unsigned_decimal(raw, unsigned_body, format)?;

    match kind {
        DecimalFieldKind::Quantity => {
            if is_negative {
                return Err(format!("quantity '{raw}' must be strictly positive"));
            }
            parse_fill_quantity(&canonical_unsigned).map_err(|err| err.to_string())
        }
        DecimalFieldKind::Price => {
            if is_negative {
                return Err(format!("price '{raw}' must be strictly positive"));
            }
            parse_fill_price(&canonical_unsigned).map_err(|err| err.to_string())
        }
        DecimalFieldKind::Cost => {
            let parsed_magnitude =
                parse_fill_cost(&canonical_unsigned).map_err(|err| err.to_string())?;
            match format.cost_sign_convention {
                CostSignConvention::NonNegative => {
                    if is_negative && !parsed_magnitude.is_zero() {
                        return Err(format!(
                            "cost '{raw}' must be non-negative under costSignConvention 'nonNegative'"
                        ));
                    }
                    Ok(parsed_magnitude)
                }
                CostSignConvention::NegativeAsCost => {
                    if !is_negative && !parsed_magnitude.is_zero() {
                        return Err(format!(
                            "cost '{raw}' must be negative (or zero) under costSignConvention 'negativeAsCost'"
                        ));
                    }
                    Ok(parsed_magnitude)
                }
                CostSignConvention::Absolute => Ok(parsed_magnitude),
            }
        }
    }
}

/// Formats a validated [`Decimal`] into a canonical base-10 string without `-0`.
pub fn canonical_decimal_string(mut value: Decimal) -> String {
    if value.is_zero() {
        value.set_sign_positive(true);
    }
    value.to_string()
}

/// Formats a validated [`Decimal`] into a scale-normalized canonical base-10
/// string (`1.0` -> `"1"`, `100.00` -> `"100"`, `0.50` -> `"0.5"`, `-0.00` -> `"0"`)
/// for deterministic synthetic fill identity hashing so mathematically
/// equivalent numeric representations produce identical duplicate fingerprints.
pub fn normalized_decimal_identity_string(mut value: Decimal) -> String {
    if value.is_zero() {
        value.set_sign_positive(true);
        return "0".to_string();
    }
    value.normalize().to_string()
}

/// Splits a validated non-negative round-trip cost from a completed trade row
/// across entry and exit fills while guaranteeing exact conservation
/// (`entry + exit == total`) and `scale <= MAX_INPUT_SCALE` on both legs.
pub fn split_completed_trade_cost(
    total: Decimal,
    allocation: CompletedTradeCostAllocation,
) -> (Decimal, Decimal) {
    match allocation {
        CompletedTradeCostAllocation::EntryOnly => (total, Decimal::ZERO),
        CompletedTradeCostAllocation::ExitOnly => (Decimal::ZERO, total),
        CompletedTradeCostAllocation::SplitEvenly => {
            if total.is_zero() {
                return (Decimal::ZERO, Decimal::ZERO);
            }
            let target_scale = total.scale().saturating_add(1).min(MAX_INPUT_SCALE);
            let scale_diff = target_scale.saturating_sub(total.scale());
            let factor = 10_i128.pow(scale_diff);
            let total_units = total
                .mantissa()
                .checked_mul(factor)
                .expect("validated fill cost fits in i128 at scale <= 10");
            let entry_units = total_units / 2;
            let exit_units = total_units - entry_units;

            let entry = Decimal::from_i128_with_scale(entry_units, target_scale).normalize();
            let exit = Decimal::from_i128_with_scale(exit_units, target_scale).normalize();
            debug_assert_eq!(entry + exit, total);
            debug_assert!(entry.scale() <= MAX_INPUT_SCALE);
            debug_assert!(exit.scale() <= MAX_INPUT_SCALE);
            (entry, exit)
        }
    }
}

fn strip_currency_symbols<'a>(mut value: &'a str, symbols: &[String]) -> &'a str {
    if symbols.is_empty() {
        return value;
    }
    loop {
        let mut changed = false;
        let trimmed = value.trim();
        for sym in symbols {
            if let Some(rest) = trimmed.strip_prefix(sym.as_str()) {
                value = rest.trim();
                changed = true;
                break;
            }
            if let Some(rest) = trimmed.strip_suffix(sym.as_str()) {
                value = rest.trim();
                changed = true;
                break;
            }
        }
        if !changed {
            return trimmed;
        }
    }
}

fn normalize_unsigned_decimal(
    raw: &str,
    unsigned: &str,
    format: &NumberFormatConfig,
) -> Result<String, String> {
    let dec_sep = format.decimal_separator.as_char();
    let mut parts = unsigned.split(dec_sep);
    let int_raw = parts.next().unwrap_or("");
    let frac_raw = parts.next();
    if parts.next().is_some() {
        return Err(format!(
            "invalid decimal '{raw}': multiple decimal separators '{dec_sep}'"
        ));
    }
    if int_raw.is_empty() {
        return Err(format!("invalid decimal '{raw}': missing integer digits"));
    }

    let int_digits = normalize_integer_grouping(raw, int_raw, format)?;

    match frac_raw {
        None => Ok(int_digits),
        Some(frac) => {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "invalid decimal '{raw}': invalid fractional digits '{frac}'"
                ));
            }
            Ok(format!("{int_digits}.{frac}"))
        }
    }
}

fn normalize_integer_grouping(
    raw: &str,
    int_raw: &str,
    format: &NumberFormatConfig,
) -> Result<String, String> {
    let Some(thousands) = format.thousands_separator else {
        if !int_raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "invalid decimal '{raw}': unexpected character in integer part '{int_raw}'"
            ));
        }
        return Ok(int_raw.to_string());
    };

    let sep = thousands.as_char();
    if !int_raw.contains(sep) {
        if !int_raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "invalid decimal '{raw}': unexpected character in integer part '{int_raw}'"
            ));
        }
        return Ok(int_raw.to_string());
    }

    let groups: Vec<&str> = int_raw.split(sep).collect();
    if groups.len() < 2 {
        return Err(format!("invalid decimal '{raw}': malformed grouping"));
    }
    let first = groups[0];
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "invalid decimal '{raw}': invalid thousands grouping in '{int_raw}'"
        ));
    }

    let mut digits = String::with_capacity(int_raw.len());
    digits.push_str(first);
    for group in &groups[1..] {
        if group.len() != 3 || !group.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "invalid decimal '{raw}': thousands group '{group}' must have exactly 3 digits"
            ));
        }
        digits.push_str(group);
    }

    Ok(digits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{DecimalSeparator, ThousandsSeparator};

    #[test]
    fn parses_dot_and_comma_decimals_with_strict_grouping() {
        let us = NumberFormatConfig {
            decimal_separator: DecimalSeparator::Dot,
            thousands_separator: Some(ThousandsSeparator::Comma),
            currency_symbols: vec!["$".to_string()],
            allow_parentheses_negative: true,
            cost_sign_convention: CostSignConvention::NegativeAsCost,
        };
        assert_eq!(
            parse_localized_decimal("$4,200.25", &us, DecimalFieldKind::Price)
                .expect("valid US price")
                .to_string(),
            "4200.25"
        );
        assert_eq!(
            parse_localized_decimal("($1.35)", &us, DecimalFieldKind::Cost)
                .expect("valid paren cost")
                .to_string(),
            "1.35"
        );
        assert_eq!(
            parse_localized_decimal("-$0.50", &us, DecimalFieldKind::Cost)
                .expect("valid negative cost")
                .to_string(),
            "0.50"
        );
        assert!(
            parse_localized_decimal("4,20.25", &us, DecimalFieldKind::Price).is_err(),
            "2-digit thousands group must be rejected"
        );

        let eu = NumberFormatConfig {
            decimal_separator: DecimalSeparator::Comma,
            thousands_separator: Some(ThousandsSeparator::Dot),
            currency_symbols: vec!["€".to_string()],
            allow_parentheses_negative: false,
            cost_sign_convention: CostSignConvention::NonNegative,
        };
        assert_eq!(
            parse_localized_decimal("4.200,25 €", &eu, DecimalFieldKind::Price)
                .expect("valid EU price")
                .to_string(),
            "4200.25"
        );
        assert!(
            parse_localized_decimal("4.25", &eu, DecimalFieldKind::Price).is_err(),
            "dot decimal under EU format must not silently become 425"
        );
    }

    #[test]
    fn splits_completed_trade_cost_with_exact_conservation() {
        let odd_cent = Decimal::from_str_exact("1.01").expect("valid");
        let (a, b) =
            split_completed_trade_cost(odd_cent, CompletedTradeCostAllocation::SplitEvenly);
        assert_eq!(a.to_string(), "0.505");
        assert_eq!(b.to_string(), "0.505");
        assert_eq!(a + b, odd_cent);

        let max_scale_odd = Decimal::from_str_exact("0.0000000003").expect("valid");
        let (c, d) =
            split_completed_trade_cost(max_scale_odd, CompletedTradeCostAllocation::SplitEvenly);
        assert_eq!(c + d, max_scale_odd);
        assert!(c.scale() <= MAX_INPUT_SCALE);
        assert!(d.scale() <= MAX_INPUT_SCALE);
        assert!(parse_fill_cost(&c.to_string()).is_ok());
        assert!(parse_fill_cost(&d.to_string()).is_ok());
    }
}
