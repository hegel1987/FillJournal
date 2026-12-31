use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::datetime::{
    parse_fixed_utc_offset, parse_unambiguous_timezone, validate_timestamp_format, ResolvedTimezone,
};
use crate::error::ImportError;

/// Active schema version for declarative JSON CSV column mappings.
pub const MAPPING_SCHEMA_VERSION: u32 = 1;

/// Maximum allowed length for a mapping identifier.
pub const MAX_MAPPING_ID_LEN: usize = 128;

/// Row shape described by a declarative CSV mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowMode {
    /// Each valid row represents a single execution fill.
    Execution,
    /// Each valid row represents a completed round-trip trade that is converted
    /// into deterministic opening and closing execution fills.
    CompletedTrade,
}

/// Declarative selector for a CSV column, either by header name or by 0-based
/// column index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColumnRef {
    Header(String),
    Index(usize),
}

impl ColumnRef {
    fn validate(&self, field: &'static str, has_header: bool) -> Result<(), ImportError> {
        match self {
            Self::Header(name) => {
                if !has_header {
                    return Err(ImportError::InvalidMapping {
                        field,
                        detail: format!(
                            "cannot reference column header '{name}' when csv.hasHeader is false; use {{\"index\": N}}"
                        ),
                    });
                }
                if name.trim().is_empty() {
                    return Err(ImportError::InvalidMapping {
                        field,
                        detail: "column header reference must not be empty".to_string(),
                    });
                }
                Ok(())
            }
            Self::Index(_) => Ok(()),
        }
    }
}

/// Decimal point character used by numeric columns in a CSV file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DecimalSeparator {
    #[default]
    #[serde(rename = ".")]
    Dot,
    #[serde(rename = ",")]
    Comma,
}

impl DecimalSeparator {
    pub const fn as_char(self) -> char {
        match self {
            Self::Dot => '.',
            Self::Comma => ',',
        }
    }
}

/// Optional thousands/grouping separator used in integer parts of localized
/// decimal values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThousandsSeparator {
    #[serde(rename = ",")]
    Comma,
    #[serde(rename = ".")]
    Dot,
    #[serde(rename = " ")]
    Space,
    #[serde(rename = "\u{00a0}")]
    NoBreakSpace,
    #[serde(rename = "\u{202f}")]
    NarrowNoBreakSpace,
    #[serde(rename = "'")]
    Apostrophe,
    #[serde(rename = "_")]
    Underscore,
}

impl ThousandsSeparator {
    pub const fn as_char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Dot => '.',
            Self::Space => ' ',
            Self::NoBreakSpace => '\u{00a0}',
            Self::NarrowNoBreakSpace => '\u{202f}',
            Self::Apostrophe => '\'',
            Self::Underscore => '_',
        }
    }
}

/// Sign convention for commission and fee columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CostSignConvention {
    /// Costs must be `>= 0`. Negative values are reported as invalid rows.
    #[default]
    NonNegative,
    /// Costs are exported as negative outflows (`-1.25` -> `1.25`, `0` -> `0`);
    /// strictly positive values are reported as invalid rows.
    NegativeAsCost,
    /// Either positive or negative values are normalized to their exact
    /// non-negative magnitude.
    Absolute,
}

/// How round-trip commission/fee values on completed trade rows are allocated
/// across the generated entry and exit execution fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompletedTradeCostAllocation {
    /// Splits total cost evenly across entry and exit using exact base-10
    /// arithmetic with remainder conservation (`entry + exit == total`).
    #[default]
    SplitEvenly,
    /// Assigns the entire cost to the entry fill (`exit = 0`).
    EntryOnly,
    /// Assigns the entire cost to the exit fill (`entry = 0`).
    ExitOnly,
}

fn default_delimiter() -> String {
    ",".to_string()
}

fn default_quote_char() -> String {
    "\"".to_string()
}

fn default_true() -> bool {
    true
}

/// Low-level CSV tokenization settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CsvFormatConfig {
    #[serde(default = "default_delimiter")]
    pub delimiter: String,
    #[serde(default = "default_quote_char")]
    pub quote_char: String,
    #[serde(default = "default_true")]
    pub has_header: bool,
    #[serde(default)]
    pub skip_rows: usize,
    #[serde(default = "default_true")]
    pub trim_fields: bool,
    #[serde(default = "default_true")]
    pub ignore_empty_rows: bool,
    #[serde(default)]
    pub comment_prefix: Option<String>,
}

impl Default for CsvFormatConfig {
    fn default() -> Self {
        Self {
            delimiter: default_delimiter(),
            quote_char: default_quote_char(),
            has_header: true,
            skip_rows: 0,
            trim_fields: true,
            ignore_empty_rows: true,
            comment_prefix: None,
        }
    }
}

impl CsvFormatConfig {
    pub fn delimiter_byte(&self) -> Result<u8, ImportError> {
        let bytes = self.delimiter.as_bytes();
        if bytes.len() != 1 {
            return Err(ImportError::InvalidMapping {
                field: "csv.delimiter",
                detail: format!(
                    "delimiter '{}' must be a single ASCII character",
                    self.delimiter
                ),
            });
        }
        let byte = bytes[0];
        if byte == b'\r' || byte == b'\n' || !(byte == b'\t' || (0x20..=0x7e).contains(&byte)) {
            return Err(ImportError::InvalidMapping {
                field: "csv.delimiter",
                detail: "delimiter must be tab or a printable ASCII character (excluding CR/LF)"
                    .to_string(),
            });
        }
        Ok(byte)
    }

    pub fn quote_byte(&self) -> Result<u8, ImportError> {
        let bytes = self.quote_char.as_bytes();
        if bytes.len() != 1 {
            return Err(ImportError::InvalidMapping {
                field: "csv.quoteChar",
                detail: format!(
                    "quoteChar '{}' must be a single ASCII character",
                    self.quote_char
                ),
            });
        }
        let byte = bytes[0];
        if !(0x21..=0x7e).contains(&byte) {
            return Err(ImportError::InvalidMapping {
                field: "csv.quoteChar",
                detail: "quoteChar must be a printable non-whitespace ASCII character".to_string(),
            });
        }
        Ok(byte)
    }
}

/// Localized exact base-10 decimal parsing rules.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumberFormatConfig {
    #[serde(default)]
    pub decimal_separator: DecimalSeparator,
    #[serde(default)]
    pub thousands_separator: Option<ThousandsSeparator>,
    #[serde(default)]
    pub currency_symbols: Vec<String>,
    #[serde(default)]
    pub allow_parentheses_negative: bool,
    #[serde(default)]
    pub cost_sign_convention: CostSignConvention,
}

/// Declarative timezone policy for timestamps that lack an explicit offset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum TimezoneConfig {
    /// Require an explicit UTC designator or numeric offset in the CSV, or ask
    /// the user to choose a timezone during preview.
    #[default]
    RequireExplicit,
    /// Interpret naive timestamps in the given IANA timezone (for example
    /// `"America/New_York"`, `"Europe/Helsinki"`, `"UTC"`). Daylight-saving
    /// transitions (ambiguous folds and non-existent gaps) still prompt the user.
    Iana { timezone: String },
    /// Interpret naive timestamps using a fixed UTC offset such as `"+02:00"`
    /// or `"-05:00"`.
    FixedOffset { offset: String },
}

/// Date/time format strings and timezone rules for parsing CSV timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimestampConfig {
    pub formats: Vec<String>,
    #[serde(default)]
    pub timezone: TimezoneConfig,
}

/// Default fallback values when account or contract columns are omitted or blank.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MappingDefaults {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub contract: Option<String>,
}

/// Case-insensitive tokens mapped to `Side::Buy` and `Side::Sell`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideValuesConfig {
    pub buy: Vec<String>,
    pub sell: Vec<String>,
}

impl Default for SideValuesConfig {
    fn default() -> Self {
        Self {
            buy: vec![
                "buy".to_string(),
                "b".to_string(),
                "bot".to_string(),
                "bought".to_string(),
                "long".to_string(),
            ],
            sell: vec![
                "sell".to_string(),
                "s".to_string(),
                "sld".to_string(),
                "sold".to_string(),
                "short".to_string(),
            ],
        }
    }
}

/// Case-insensitive tokens mapped to long (`Buy` -> `Sell`) and short
/// (`Sell` -> `Buy`) completed trade rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DirectionValuesConfig {
    pub long: Vec<String>,
    pub short: Vec<String>,
}

impl Default for DirectionValuesConfig {
    fn default() -> Self {
        Self {
            long: vec![
                "long".to_string(),
                "buy".to_string(),
                "b".to_string(),
                "l".to_string(),
            ],
            short: vec!["short".to_string(), "sell".to_string(), "s".to_string()],
        }
    }
}

/// Column mapping for execution-row CSV files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionColumns {
    #[serde(default)]
    pub fill_id: Option<ColumnRef>,
    #[serde(default)]
    pub order_id: Option<ColumnRef>,
    #[serde(default)]
    pub sequence: Option<ColumnRef>,
    #[serde(default)]
    pub timestamp: Option<ColumnRef>,
    #[serde(default)]
    pub date: Option<ColumnRef>,
    #[serde(default)]
    pub time: Option<ColumnRef>,
    #[serde(default)]
    pub timezone: Option<ColumnRef>,
    #[serde(default)]
    pub account_id: Option<ColumnRef>,
    #[serde(default)]
    pub contract: Option<ColumnRef>,
    pub side: ColumnRef,
    pub quantity: ColumnRef,
    pub price: ColumnRef,
    #[serde(default)]
    pub commission: Option<ColumnRef>,
    #[serde(default)]
    pub fee: Option<ColumnRef>,
}

/// Column mapping for completed round-trip trade rows that are converted into
/// deterministic opening and closing execution fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletedTradeColumns {
    #[serde(default)]
    pub trade_id: Option<ColumnRef>,
    #[serde(default)]
    pub entry_fill_id: Option<ColumnRef>,
    #[serde(default)]
    pub exit_fill_id: Option<ColumnRef>,
    #[serde(default)]
    pub entry_order_id: Option<ColumnRef>,
    #[serde(default)]
    pub exit_order_id: Option<ColumnRef>,
    #[serde(default)]
    pub account_id: Option<ColumnRef>,
    #[serde(default)]
    pub contract: Option<ColumnRef>,
    pub direction: ColumnRef,
    pub quantity: ColumnRef,
    #[serde(default)]
    pub entry_timestamp: Option<ColumnRef>,
    #[serde(default)]
    pub entry_date: Option<ColumnRef>,
    #[serde(default)]
    pub entry_time: Option<ColumnRef>,
    #[serde(default)]
    pub exit_timestamp: Option<ColumnRef>,
    #[serde(default)]
    pub exit_date: Option<ColumnRef>,
    #[serde(default)]
    pub exit_time: Option<ColumnRef>,
    #[serde(default)]
    pub timezone: Option<ColumnRef>,
    pub entry_price: ColumnRef,
    pub exit_price: ColumnRef,
    #[serde(default)]
    pub commission: Option<ColumnRef>,
    #[serde(default)]
    pub entry_commission: Option<ColumnRef>,
    #[serde(default)]
    pub exit_commission: Option<ColumnRef>,
    #[serde(default)]
    pub fee: Option<ColumnRef>,
    #[serde(default)]
    pub entry_fee: Option<ColumnRef>,
    #[serde(default)]
    pub exit_fee: Option<ColumnRef>,
}

/// Row-mode-specific declarative column specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "rowMode", rename_all = "camelCase")]
pub enum RowMappingSpec {
    #[serde(rename_all = "camelCase")]
    Execution {
        #[serde(default)]
        side_values: SideValuesConfig,
        columns: Box<ExecutionColumns>,
    },
    #[serde(rename_all = "camelCase")]
    CompletedTrade {
        #[serde(default)]
        direction_values: DirectionValuesConfig,
        #[serde(default)]
        cost_allocation: CompletedTradeCostAllocation,
        columns: Box<CompletedTradeColumns>,
    },
}

/// Complete declarative JSON column mapping profile for general CSV imports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvMappingProfile {
    pub schema_version: u32,
    pub mapping_id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub csv: CsvFormatConfig,
    #[serde(default)]
    pub number_format: NumberFormatConfig,
    pub timestamp: TimestampConfig,
    #[serde(default)]
    pub defaults: MappingDefaults,
    #[serde(flatten)]
    pub row_spec: RowMappingSpec,
}

impl CsvMappingProfile {
    /// Parses and strictly validates a declarative JSON column mapping string.
    pub fn from_json_str(json: &str) -> Result<Self, ImportError> {
        let profile: Self =
            serde_json::from_str(json).map_err(|err| ImportError::InvalidMappingJson {
                detail: err.to_string(),
            })?;
        profile.validate()?;
        Ok(profile)
    }

    /// Serializes this mapping profile to pretty-printed canonical JSON.
    pub fn to_json_pretty(&self) -> Result<String, ImportError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|err| ImportError::InvalidMappingJson {
            detail: err.to_string(),
        })
    }

    /// Returns the row mode (`Execution` or `CompletedTrade`) of this mapping.
    pub const fn row_mode(&self) -> RowMode {
        match self.row_spec {
            RowMappingSpec::Execution { .. } => RowMode::Execution,
            RowMappingSpec::CompletedTrade { .. } => RowMode::CompletedTrade,
        }
    }

    /// Validates all declarative mapping invariants before use or persistence.
    pub fn validate(&self) -> Result<(), ImportError> {
        if self.schema_version != MAPPING_SCHEMA_VERSION {
            return Err(ImportError::InvalidMapping {
                field: "schemaVersion",
                detail: format!(
                    "unsupported mapping schemaVersion {} (expected {MAPPING_SCHEMA_VERSION})",
                    self.schema_version
                ),
            });
        }

        validate_mapping_identifier("mappingId", &self.mapping_id)?;
        if self.mapping_id.len() > MAX_MAPPING_ID_LEN {
            return Err(ImportError::InvalidMapping {
                field: "mappingId",
                detail: format!("mappingId exceeds maximum length of {MAX_MAPPING_ID_LEN} bytes"),
            });
        }

        if self.name.trim().is_empty() {
            return Err(ImportError::InvalidMapping {
                field: "name",
                detail: "mapping name must not be empty".to_string(),
            });
        }

        let delim = self.csv.delimiter_byte()?;
        let quote = self.csv.quote_byte()?;
        if delim == quote {
            return Err(ImportError::InvalidMapping {
                field: "csv.quoteChar",
                detail: "quoteChar must differ from delimiter".to_string(),
            });
        }
        if let Some(prefix) = &self.csv.comment_prefix {
            if prefix.is_empty() {
                return Err(ImportError::InvalidMapping {
                    field: "csv.commentPrefix",
                    detail: "commentPrefix must be null or non-empty".to_string(),
                });
            }
        }

        if let Some(thousands) = self.number_format.thousands_separator {
            if thousands.as_char() == self.number_format.decimal_separator.as_char() {
                return Err(ImportError::InvalidMapping {
                    field: "numberFormat.thousandsSeparator",
                    detail: "thousandsSeparator must differ from decimalSeparator".to_string(),
                });
            }
        }
        for sym in &self.number_format.currency_symbols {
            if sym.trim().is_empty() {
                return Err(ImportError::InvalidMapping {
                    field: "numberFormat.currencySymbols",
                    detail: "currency symbol entries must not be empty".to_string(),
                });
            }
        }

        if self.timestamp.formats.is_empty() {
            return Err(ImportError::InvalidMapping {
                field: "timestamp.formats",
                detail: "at least one timestamp format is required".to_string(),
            });
        }
        for fmt in &self.timestamp.formats {
            validate_timestamp_format(fmt).map_err(|detail| ImportError::InvalidMapping {
                field: "timestamp.formats",
                detail,
            })?;
        }

        match &self.timestamp.timezone {
            TimezoneConfig::RequireExplicit => {}
            TimezoneConfig::Iana { timezone } => {
                match parse_unambiguous_timezone(timezone.trim()) {
                    Ok(ResolvedTimezone::Iana(_)) => {}
                    Ok(ResolvedTimezone::Fixed(_)) => {
                        return Err(ImportError::InvalidMapping {
                        field: "timestamp.timezone.timezone",
                        detail: format!(
                            "'{timezone}' is a numeric offset; use mode 'fixedOffset' instead of 'iana'"
                        ),
                    });
                    }
                    Err(detail) => {
                        return Err(ImportError::InvalidMapping {
                            field: "timestamp.timezone.timezone",
                            detail,
                        });
                    }
                }
            }
            TimezoneConfig::FixedOffset { offset } => {
                parse_fixed_utc_offset(offset.trim()).map_err(|detail| {
                    ImportError::InvalidMapping {
                        field: "timestamp.timezone.offset",
                        detail,
                    }
                })?;
            }
        }

        if let Some(default_acc) = &self.defaults.account_id {
            validate_mapping_identifier("defaults.accountId", default_acc)?;
        }
        if let Some(default_contract) = &self.defaults.contract {
            validate_mapping_identifier("defaults.contract", default_contract)?;
        }

        let has_header = self.csv.has_header;
        match &self.row_spec {
            RowMappingSpec::Execution {
                side_values,
                columns,
            } => {
                validate_token_pair(
                    "sideValues.buy",
                    &side_values.buy,
                    "sideValues.sell",
                    &side_values.sell,
                )?;
                validate_opt_col(&columns.fill_id, "columns.fillId", has_header)?;
                validate_opt_col(&columns.order_id, "columns.orderId", has_header)?;
                validate_opt_col(&columns.sequence, "columns.sequence", has_header)?;
                validate_opt_col(&columns.timestamp, "columns.timestamp", has_header)?;
                validate_opt_col(&columns.date, "columns.date", has_header)?;
                validate_opt_col(&columns.time, "columns.time", has_header)?;
                validate_opt_col(&columns.timezone, "columns.timezone", has_header)?;
                validate_opt_col(&columns.account_id, "columns.accountId", has_header)?;
                validate_opt_col(&columns.contract, "columns.contract", has_header)?;
                columns.side.validate("columns.side", has_header)?;
                columns.quantity.validate("columns.quantity", has_header)?;
                columns.price.validate("columns.price", has_header)?;
                validate_opt_col(&columns.commission, "columns.commission", has_header)?;
                validate_opt_col(&columns.fee, "columns.fee", has_header)?;

                validate_timestamp_column_pair(
                    "columns.timestamp",
                    &columns.timestamp,
                    &columns.date,
                    &columns.time,
                )?;
            }
            RowMappingSpec::CompletedTrade {
                direction_values,
                columns,
                ..
            } => {
                validate_token_pair(
                    "directionValues.long",
                    &direction_values.long,
                    "directionValues.short",
                    &direction_values.short,
                )?;
                validate_opt_col(&columns.trade_id, "columns.tradeId", has_header)?;
                validate_opt_col(&columns.entry_fill_id, "columns.entryFillId", has_header)?;
                validate_opt_col(&columns.exit_fill_id, "columns.exitFillId", has_header)?;
                validate_opt_col(&columns.entry_order_id, "columns.entryOrderId", has_header)?;
                validate_opt_col(&columns.exit_order_id, "columns.exitOrderId", has_header)?;
                validate_opt_col(&columns.account_id, "columns.accountId", has_header)?;
                validate_opt_col(&columns.contract, "columns.contract", has_header)?;
                columns
                    .direction
                    .validate("columns.direction", has_header)?;
                columns.quantity.validate("columns.quantity", has_header)?;
                validate_opt_col(
                    &columns.entry_timestamp,
                    "columns.entryTimestamp",
                    has_header,
                )?;
                validate_opt_col(&columns.entry_date, "columns.entryDate", has_header)?;
                validate_opt_col(&columns.entry_time, "columns.entryTime", has_header)?;
                validate_opt_col(&columns.exit_timestamp, "columns.exitTimestamp", has_header)?;
                validate_opt_col(&columns.exit_date, "columns.exitDate", has_header)?;
                validate_opt_col(&columns.exit_time, "columns.exitTime", has_header)?;
                validate_opt_col(&columns.timezone, "columns.timezone", has_header)?;
                columns
                    .entry_price
                    .validate("columns.entryPrice", has_header)?;
                columns
                    .exit_price
                    .validate("columns.exitPrice", has_header)?;
                validate_opt_col(&columns.commission, "columns.commission", has_header)?;
                validate_opt_col(
                    &columns.entry_commission,
                    "columns.entryCommission",
                    has_header,
                )?;
                validate_opt_col(
                    &columns.exit_commission,
                    "columns.exitCommission",
                    has_header,
                )?;
                validate_opt_col(&columns.fee, "columns.fee", has_header)?;
                validate_opt_col(&columns.entry_fee, "columns.entryFee", has_header)?;
                validate_opt_col(&columns.exit_fee, "columns.exitFee", has_header)?;

                validate_timestamp_column_pair(
                    "columns.entryTimestamp",
                    &columns.entry_timestamp,
                    &columns.entry_date,
                    &columns.entry_time,
                )?;
                validate_timestamp_column_pair(
                    "columns.exitTimestamp",
                    &columns.exit_timestamp,
                    &columns.exit_date,
                    &columns.exit_time,
                )?;

                if columns.commission.is_some()
                    && (columns.entry_commission.is_some() || columns.exit_commission.is_some())
                {
                    return Err(ImportError::InvalidMapping {
                        field: "columns.commission",
                        detail: "cannot combine round-trip 'commission' with 'entryCommission'/'exitCommission'"
                            .to_string(),
                    });
                }
                if columns.fee.is_some()
                    && (columns.entry_fee.is_some() || columns.exit_fee.is_some())
                {
                    return Err(ImportError::InvalidMapping {
                        field: "columns.fee",
                        detail: "cannot combine round-trip 'fee' with 'entryFee'/'exitFee'"
                            .to_string(),
                    });
                }
                if let (Some(entry_id), Some(exit_id)) =
                    (&columns.entry_fill_id, &columns.exit_fill_id)
                {
                    if entry_id == exit_id {
                        return Err(ImportError::InvalidMapping {
                            field: "columns.exitFillId",
                            detail: "entryFillId and exitFillId must not reference the same column"
                                .to_string(),
                        });
                    }
                }
            }
        }

        Ok(())
    }
}

/// Summary descriptor for a built-in or stored declarative JSON mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingDescriptor {
    pub mapping_id: String,
    pub name: String,
    pub description: Option<String>,
    pub row_mode: RowMode,
    pub is_built_in: bool,
    pub mapping_json: String,
}

const BUILTIN_MAPPING_FILES: &[&str] = &[
    include_str!("../mappings/generic-executions-iso.json"),
    include_str!("../mappings/generic-executions-eu.json"),
    include_str!("../mappings/generic-completed-trades.json"),
];

/// Returns all built-in declarative JSON column mapping profiles shipped with
/// FillJournal, validated deterministically in `mapping_id` order.
pub fn builtin_csv_mappings() -> Vec<CsvMappingProfile> {
    let mut mappings: Vec<CsvMappingProfile> = BUILTIN_MAPPING_FILES
        .iter()
        .map(|raw| {
            CsvMappingProfile::from_json_str(raw)
                .expect("built-in declarative JSON mapping must always be valid")
        })
        .collect();
    mappings.sort_by(|a, b| a.mapping_id.cmp(&b.mapping_id));
    mappings
}

/// Looks up a built-in declarative JSON mapping by `mapping_id`.
pub fn get_builtin_csv_mapping(mapping_id: &str) -> Option<CsvMappingProfile> {
    builtin_csv_mappings()
        .into_iter()
        .find(|profile| profile.mapping_id == mapping_id)
}

/// Returns true if `mapping_id` belongs to a built-in mapping preset.
pub fn is_builtin_mapping_id(mapping_id: &str) -> bool {
    get_builtin_csv_mapping(mapping_id).is_some()
}

/// Returns built-in declarative JSON mapping descriptors suitable for IPC/UI display.
pub fn builtin_mapping_descriptors() -> Vec<MappingDescriptor> {
    builtin_csv_mappings()
        .into_iter()
        .map(|profile| {
            let mapping_json = profile
                .to_json_pretty()
                .expect("validated built-in mapping serializes to JSON");
            MappingDescriptor {
                mapping_id: profile.mapping_id.clone(),
                name: profile.name.clone(),
                description: profile.description.clone(),
                row_mode: profile.row_mode(),
                is_built_in: true,
                mapping_json,
            }
        })
        .collect()
}

fn validate_opt_col(
    col: &Option<ColumnRef>,
    field: &'static str,
    has_header: bool,
) -> Result<(), ImportError> {
    if let Some(c) = col {
        c.validate(field, has_header)?;
    }
    Ok(())
}

fn validate_timestamp_column_pair(
    ts_field: &'static str,
    timestamp: &Option<ColumnRef>,
    date: &Option<ColumnRef>,
    time: &Option<ColumnRef>,
) -> Result<(), ImportError> {
    match (timestamp, date, time) {
        (Some(_), None, None) => Ok(()),
        (None, Some(_), Some(_)) => Ok(()),
        (Some(_), _, _) => Err(ImportError::InvalidMapping {
            field: ts_field,
            detail: "specify either a combined timestamp column or separate date+time columns, not both"
                .to_string(),
        }),
        (None, _, _) => Err(ImportError::InvalidMapping {
            field: ts_field,
            detail: "must specify either a combined timestamp column or both separate date and time columns"
                .to_string(),
        }),
    }
}

fn validate_token_pair(
    left_field: &'static str,
    left: &[String],
    right_field: &'static str,
    right: &[String],
) -> Result<(), ImportError> {
    if left.is_empty() {
        return Err(ImportError::InvalidMapping {
            field: left_field,
            detail: "must contain at least one token".to_string(),
        });
    }
    if right.is_empty() {
        return Err(ImportError::InvalidMapping {
            field: right_field,
            detail: "must contain at least one token".to_string(),
        });
    }

    let mut left_set = BTreeSet::new();
    for token in left {
        let norm = token.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return Err(ImportError::InvalidMapping {
                field: left_field,
                detail: "tokens must not be empty".to_string(),
            });
        }
        left_set.insert(norm);
    }

    for token in right {
        let norm = token.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return Err(ImportError::InvalidMapping {
                field: right_field,
                detail: "tokens must not be empty".to_string(),
            });
        }
        if left_set.contains(&norm) {
            return Err(ImportError::InvalidMapping {
                field: right_field,
                detail: format!("token '{token}' appears in both opposing value lists"),
            });
        }
    }

    Ok(())
}

pub(crate) fn validate_mapping_identifier(
    field: &'static str,
    value: &str,
) -> Result<(), ImportError> {
    if value.trim().is_empty() {
        return Err(ImportError::InvalidMapping {
            field,
            detail: "must not be empty".to_string(),
        });
    }
    if value != value.trim() {
        return Err(ImportError::InvalidMapping {
            field,
            detail: "must not contain leading or trailing whitespace".to_string(),
        });
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(ImportError::InvalidMapping {
            field,
            detail: "must not contain ASCII control characters".to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_mappings_parse_validate_and_round_trip() {
        let presets = builtin_csv_mappings();
        assert_eq!(presets.len(), 3);
        let ids: Vec<&str> = presets.iter().map(|p| p.mapping_id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "generic-completed-trades",
                "generic-executions-eu",
                "generic-executions-iso",
            ]
        );
        for preset in presets {
            let json = preset.to_json_pretty().expect("serialize");
            let reparsed = CsvMappingProfile::from_json_str(&json).expect("reparse");
            assert_eq!(reparsed, preset);
        }
    }

    #[test]
    fn rejects_conflicting_decimal_and_thousands_separators() {
        let mut profile =
            get_builtin_csv_mapping("generic-executions-eu").expect("eu preset exists");
        profile.number_format.decimal_separator = DecimalSeparator::Comma;
        profile.number_format.thousands_separator = Some(ThousandsSeparator::Comma);
        let err = profile
            .validate()
            .expect_err("identical separators must fail validation");
        assert!(matches!(
            err,
            ImportError::InvalidMapping {
                field: "numberFormat.thousandsSeparator",
                ..
            }
        ));
    }

    #[test]
    fn rejects_header_column_ref_when_has_header_is_false() {
        let mut profile =
            get_builtin_csv_mapping("generic-executions-iso").expect("iso preset exists");
        profile.csv.has_header = false;
        let err = profile
            .validate()
            .expect_err("header ref without header row must fail");
        assert!(matches!(err, ImportError::InvalidMapping { .. }));
    }
}
