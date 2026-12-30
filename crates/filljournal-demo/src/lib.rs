use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Default seed used when no custom seed is specified.
pub const DEFAULT_SEED: u64 = 20_260_105;

/// Schema version emitted in serialized JSON datasets.
pub const SCHEMA_VERSION: u32 = 1;

/// Fixed UTC starting timestamp (`2026-01-05T14:30:00Z`) in Unix seconds.
///
/// Using a fixed epoch guarantees that generated timestamps never depend on the
/// system clock or local timezone.
pub const FIXED_START_EPOCH_SECS: i64 = 1_767_623_400;

/// Fixed UTC starting timestamp formatted as RFC 3339.
pub const FIXED_START_UTC: &str = "2026-01-05T14:30:00Z";

/// Supported deterministic serialization formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Csv,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OutputFormat {
    type Err = DemoError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            other => Err(DemoError::InvalidFormat(other.to_string())),
        }
    }
}

/// Errors produced by synthetic data serialization or configuration parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DemoError {
    InvalidFormat(String),
    Serialization(String),
}

impl fmt::Display for DemoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(value) => {
                write!(f, "unsupported format '{value}' (expected 'json' or 'csv')")
            }
            Self::Serialization(message) => write!(f, "serialization failed: {message}"),
        }
    }
}

impl std::error::Error for DemoError {}

/// Account classification for synthetic demo accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccountKind {
    Demo,
    Paper,
}

/// Synthetic trading account included in a generated dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticAccount {
    pub account_id: String,
    pub label: String,
    pub kind: AccountKind,
    pub currency: String,
}

/// Broad classification for fictional synthetic instruments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssetClass {
    SyntheticFuture,
    SyntheticCommodity,
    SyntheticEquity,
}

/// Fictional instrument definition used by the synthetic generator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticInstrument {
    pub symbol: String,
    pub name: String,
    pub asset_class: AssetClass,
    pub currency: String,
    pub tick_size_cents: i64,
    pub point_value_cents: i64,
}

/// Order execution side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }
}

/// Completion state of the parent order immediately after a fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionStatus {
    Partial,
    Complete,
}

impl ExecutionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Partial => "partial",
            Self::Complete => "complete",
        }
    }
}

/// A single synthetic fill record.
///
/// Prices, commissions, and optional fees are represented in integer minor
/// currency units (cents) to avoid floating-point drift across platforms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticFill {
    pub fill_id: String,
    pub order_id: String,
    pub timestamp_utc: String,
    pub account_id: String,
    pub instrument: String,
    pub side: Side,
    pub order_quantity: u32,
    pub fill_quantity: u32,
    pub remaining_quantity: u32,
    pub execution_status: ExecutionStatus,
    pub price_cents: i64,
    pub commission_cents: i64,
    pub fee_cents: Option<i64>,
    pub tags: Vec<String>,
}

impl SyntheticFill {
    /// Returns true if this fill is one leg of a multi-fill partial execution.
    pub fn is_partial_fill(&self) -> bool {
        self.fill_quantity < self.order_quantity
    }

    /// Returns true if this fill is tagged as a synthetic position reversal.
    pub fn is_position_reversal(&self) -> bool {
        self.tags.iter().any(|tag| tag == "position_reversal")
    }

    /// Returns true if this fill omits its exchange/clearing fee.
    pub fn is_missing_fee(&self) -> bool {
        self.fee_cents.is_none()
    }
}

/// Deterministic summary counts computed over a generated dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticDatasetSummary {
    pub account_count: u32,
    pub instrument_count: u32,
    pub order_count: u32,
    pub fill_count: u32,
    pub partial_fill_count: u32,
    pub position_reversal_count: u32,
    pub missing_fee_count: u32,
}

/// Complete deterministic synthetic demo dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticDataset {
    pub schema_version: u32,
    pub seed: u64,
    pub start_time_utc: String,
    pub accounts: Vec<SyntheticAccount>,
    pub instruments: Vec<SyntheticInstrument>,
    pub fills: Vec<SyntheticFill>,
    pub summary: SyntheticDatasetSummary,
}

#[derive(Debug, Clone, Copy)]
struct InstrumentSpec {
    symbol: &'static str,
    name: &'static str,
    asset_class: AssetClass,
    tick_size_cents: i64,
    point_value_cents: i64,
    base_price_cents: i64,
    commission_per_unit_cents: i64,
    fee_per_unit_cents: i64,
    lot_multiplier: u32,
}

const ACCOUNTS: [(&str, &str, AccountKind); 3] = [
    ("DEMO-A", "Demo Primary", AccountKind::Demo),
    ("DEMO-B", "Demo Secondary", AccountKind::Demo),
    ("PAPER-A", "Paper Trading", AccountKind::Paper),
];

const INSTRUMENTS: [InstrumentSpec; 4] = [
    InstrumentSpec {
        symbol: "SYN-IDX",
        name: "Synthetic Index Micro",
        asset_class: AssetClass::SyntheticFuture,
        tick_size_cents: 25,
        point_value_cents: 500,
        base_price_cents: 420_000,
        commission_per_unit_cents: 65,
        fee_per_unit_cents: 28,
        lot_multiplier: 1,
    },
    InstrumentSpec {
        symbol: "SYN-TEC",
        name: "Synthetic Tech Mini",
        asset_class: AssetClass::SyntheticFuture,
        tick_size_cents: 25,
        point_value_cents: 200,
        base_price_cents: 185_000,
        commission_per_unit_cents: 85,
        fee_per_unit_cents: 32,
        lot_multiplier: 1,
    },
    InstrumentSpec {
        symbol: "SYN-MET",
        name: "Synthetic Metals Micro",
        asset_class: AssetClass::SyntheticCommodity,
        tick_size_cents: 10,
        point_value_cents: 1_000,
        base_price_cents: 245_000,
        commission_per_unit_cents: 75,
        fee_per_unit_cents: 35,
        lot_multiplier: 1,
    },
    InstrumentSpec {
        symbol: "SYN-EQ",
        name: "Synthetic Equity Alpha",
        asset_class: AssetClass::SyntheticEquity,
        tick_size_cents: 1,
        point_value_cents: 100,
        base_price_cents: 12_800,
        commission_per_unit_cents: 5,
        fee_per_unit_cents: 2,
        lot_multiplier: 10,
    },
];

/// Platform-independent 64-bit SplitMix64 PRNG.
///
/// Avoids external RNG dependencies and guarantees identical sequences on every
/// target architecture and operating system.
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_range_u64(&mut self, bound: u64) -> u64 {
        assert!(bound > 0, "bound must be positive");
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % bound;
            }
        }
    }

    fn gen_range_u32(&mut self, min: u32, max_inclusive: u32) -> u32 {
        assert!(min <= max_inclusive, "min must be <= max_inclusive");
        let span = u64::from(max_inclusive - min) + 1;
        min + u32::try_from(self.gen_range_u64(span)).expect("range fits in u32")
    }

    fn gen_range_i64(&mut self, min: i64, max_inclusive: i64) -> i64 {
        assert!(min <= max_inclusive, "min must be <= max_inclusive");
        let span = u64::try_from(i128::from(max_inclusive) - i128::from(min) + 1)
            .expect("range fits in u64");
        min + i64::try_from(self.gen_range_u64(span)).expect("offset fits in i64")
    }

    fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn gen_side(&mut self) -> Side {
        if self.gen_bool() {
            Side::Buy
        } else {
            Side::Sell
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum FeeMode {
    Standard,
    MissingAll,
    MissingLast,
}

struct GeneratorState {
    rng: SplitMix64,
    clock_epoch_secs: i64,
    next_order_number: u32,
    next_fill_number: u32,
    prices: BTreeMap<&'static str, i64>,
    fills: Vec<SyntheticFill>,
}

impl GeneratorState {
    fn new(seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let mut prices = BTreeMap::new();
        for spec in INSTRUMENTS {
            let opening_ticks = rng.gen_range_i64(-24, 24);
            let opening_price = spec.base_price_cents + opening_ticks * spec.tick_size_cents;
            prices.insert(spec.symbol, opening_price.max(spec.tick_size_cents * 10));
        }

        Self {
            rng,
            clock_epoch_secs: FIXED_START_EPOCH_SECS,
            next_order_number: 1,
            next_fill_number: 1,
            prices,
            fills: Vec::new(),
        }
    }

    fn emit_order(
        &mut self,
        account_id: &'static str,
        spec: InstrumentSpec,
        side: Side,
        fill_parts: &[u32],
        fee_mode: FeeMode,
        scenario_tags: &[&str],
    ) {
        assert!(!fill_parts.is_empty(), "order must have at least one fill");
        let order_quantity: u32 = fill_parts.iter().copied().sum();
        assert!(order_quantity > 0, "order quantity must be positive");

        let order_id = format!("ORD-{:04}", self.next_order_number);
        self.next_order_number += 1;

        let mut remaining_quantity = order_quantity;
        let last_index = fill_parts.len() - 1;

        for (index, &fill_quantity) in fill_parts.iter().enumerate() {
            assert!(fill_quantity > 0, "fill quantity must be positive");

            let time_step = if index == 0 {
                self.rng.gen_range_i64(45, 420)
            } else {
                self.rng.gen_range_i64(2, 18)
            };
            self.clock_epoch_secs += time_step;

            let tick_move = if index == 0 {
                self.rng.gen_range_i64(-8, 8)
            } else {
                self.rng.gen_range_i64(-2, 2)
            };
            let current_price = *self
                .prices
                .get(spec.symbol)
                .expect("instrument price initialized");
            let next_price =
                (current_price + tick_move * spec.tick_size_cents).max(spec.tick_size_cents * 10);
            self.prices.insert(spec.symbol, next_price);

            remaining_quantity -= fill_quantity;
            let execution_status = if remaining_quantity > 0 {
                ExecutionStatus::Partial
            } else {
                ExecutionStatus::Complete
            };

            let qty_i64 = i64::from(fill_quantity);
            let commission_cents = spec.commission_per_unit_cents * qty_i64;
            let omit_fee = match fee_mode {
                FeeMode::Standard => false,
                FeeMode::MissingAll => true,
                FeeMode::MissingLast => index == last_index,
            };
            let fee_cents = if omit_fee {
                None
            } else {
                Some(spec.fee_per_unit_cents * qty_i64)
            };

            let mut tags = Vec::new();
            if fill_quantity < order_quantity {
                tags.push("partial_fill".to_string());
            }
            for &tag in scenario_tags {
                tags.push(tag.to_string());
            }
            if fee_cents.is_none() {
                tags.push("missing_fee".to_string());
            }

            let fill_id = format!("FILL-{:04}", self.next_fill_number);
            self.next_fill_number += 1;

            self.fills.push(SyntheticFill {
                fill_id,
                order_id: order_id.clone(),
                timestamp_utc: format_utc_timestamp(self.clock_epoch_secs),
                account_id: account_id.to_string(),
                instrument: spec.symbol.to_string(),
                side,
                order_quantity,
                fill_quantity,
                remaining_quantity,
                execution_status,
                price_cents: next_price,
                commission_cents,
                fee_cents,
                tags,
            });
        }
    }
}

/// Formats a Unix timestamp in seconds as RFC 3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`)
/// using pure Gregorian integer arithmetic with no system clock or timezone calls.
pub fn format_utc_timestamp(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs_of_day = epoch_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Standard civil-from-days algorithm for the proleptic Gregorian calendar.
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

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Generates a deterministic synthetic demo dataset using [`DEFAULT_SEED`].
pub fn generate_default_dataset() -> SyntheticDataset {
    generate_dataset(DEFAULT_SEED)
}

/// Generates a deterministic synthetic demo dataset for the given `seed`.
///
/// The generated dataset always contains:
/// - Accounts `DEMO-A`, `DEMO-B`, and `PAPER-A` (each with fills)
/// - All four fictional instruments (`SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`)
/// - Edge cases: partial fills, position reversals, and missing fees
pub fn generate_dataset(seed: u64) -> SyntheticDataset {
    let mut state = GeneratorState::new(seed);

    // Deterministically permute instruments per seed so every seed covers all
    // fictional instruments while varying which scenarios trade which symbol.
    let mut inst_order = [0usize, 1, 2, 3];
    for i in (1..inst_order.len()).rev() {
        let j = usize::try_from(state.rng.gen_range_u64((i as u64) + 1))
            .expect("instrument index fits in usize");
        inst_order.swap(i, j);
    }

    let inst_0 = INSTRUMENTS[inst_order[0]];
    let inst_1 = INSTRUMENTS[inst_order[1]];
    let inst_2 = INSTRUMENTS[inst_order[2]];
    let inst_3 = INSTRUMENTS[inst_order[3]];

    // Scenario 1 (DEMO-A): 3-part partial fill entry, scale-out, and missing-fee exit.
    {
        let side = state.rng.gen_side();
        let p1 = state.rng.gen_range_u32(1, 2) * inst_0.lot_multiplier;
        let p2 = state.rng.gen_range_u32(1, 2) * inst_0.lot_multiplier;
        let p3 = state.rng.gen_range_u32(1, 3) * inst_0.lot_multiplier;
        state.emit_order(
            "DEMO-A",
            inst_0,
            side,
            &[p1, p2, p3],
            FeeMode::Standard,
            &[],
        );
        state.emit_order(
            "DEMO-A",
            inst_0,
            side.opposite(),
            &[p1],
            FeeMode::Standard,
            &[],
        );
        state.emit_order(
            "DEMO-A",
            inst_0,
            side.opposite(),
            &[p2 + p3],
            FeeMode::MissingAll,
            &[],
        );
    }

    // Scenario 2 (DEMO-B): open position, single-fill position reversal, and 2-part exit.
    {
        let side = state.rng.gen_side();
        let q1 = state.rng.gen_range_u32(2, 4) * inst_1.lot_multiplier;
        let q2_a = state.rng.gen_range_u32(1, 2) * inst_1.lot_multiplier;
        let q2_b = state.rng.gen_range_u32(1, 2) * inst_1.lot_multiplier;
        let q2 = q2_a + q2_b;
        state.emit_order("DEMO-B", inst_1, side, &[q1], FeeMode::Standard, &[]);
        state.emit_order(
            "DEMO-B",
            inst_1,
            side.opposite(),
            &[q1 + q2],
            FeeMode::Standard,
            &["position_reversal"],
        );
        state.emit_order(
            "DEMO-B",
            inst_1,
            side,
            &[q2_a, q2_b],
            FeeMode::Standard,
            &[],
        );
    }

    // Scenario 3 (PAPER-A): missing-fee entry, scale-in add-on, and flat exit.
    {
        let side = state.rng.gen_side();
        let q1 = state.rng.gen_range_u32(1, 3) * inst_2.lot_multiplier;
        let q2 = state.rng.gen_range_u32(1, 3) * inst_2.lot_multiplier;
        state.emit_order("PAPER-A", inst_2, side, &[q1], FeeMode::MissingAll, &[]);
        state.emit_order("PAPER-A", inst_2, side, &[q2], FeeMode::Standard, &[]);
        state.emit_order(
            "PAPER-A",
            inst_2,
            side.opposite(),
            &[q1 + q2],
            FeeMode::Standard,
            &[],
        );
    }

    // Scenario 4 (DEMO-A): second position reversal on the fourth fictional instrument.
    {
        let side = state.rng.gen_side();
        let q1 = state.rng.gen_range_u32(1, 3) * inst_3.lot_multiplier;
        let q2 = state.rng.gen_range_u32(1, 3) * inst_3.lot_multiplier;
        state.emit_order("DEMO-A", inst_3, side, &[q1], FeeMode::Standard, &[]);
        state.emit_order(
            "DEMO-A",
            inst_3,
            side.opposite(),
            &[q1 + q2],
            FeeMode::Standard,
            &["position_reversal"],
        );
        state.emit_order("DEMO-A", inst_3, side, &[q2], FeeMode::Standard, &[]);
    }

    // Scenario 5 (PAPER-A): 2-part partial fill entry with missing fee on completing leg.
    {
        let side = state.rng.gen_side();
        let a = state.rng.gen_range_u32(1, 2) * inst_0.lot_multiplier;
        let b = state.rng.gen_range_u32(1, 3) * inst_0.lot_multiplier;
        state.emit_order("PAPER-A", inst_0, side, &[a, b], FeeMode::MissingLast, &[]);
        state.emit_order(
            "PAPER-A",
            inst_0,
            side.opposite(),
            &[a + b],
            FeeMode::Standard,
            &[],
        );
    }

    // Scenario 6 (DEMO-B): seed-varied round-trip trade.
    {
        let side = state.rng.gen_side();
        let use_partial = state.rng.gen_bool();
        let exit_missing_fee = state.rng.gen_bool();
        let a = state.rng.gen_range_u32(1, 2) * inst_2.lot_multiplier;
        let b = state.rng.gen_range_u32(1, 2) * inst_2.lot_multiplier;

        if use_partial {
            state.emit_order("DEMO-B", inst_2, side, &[a, b], FeeMode::Standard, &[]);
        } else {
            state.emit_order("DEMO-B", inst_2, side, &[a + b], FeeMode::Standard, &[]);
        }

        let exit_fee_mode = if exit_missing_fee {
            FeeMode::MissingAll
        } else {
            FeeMode::Standard
        };
        state.emit_order(
            "DEMO-B",
            inst_2,
            side.opposite(),
            &[a + b],
            exit_fee_mode,
            &[],
        );
    }

    let accounts: Vec<SyntheticAccount> = ACCOUNTS
        .iter()
        .map(|&(account_id, label, kind)| SyntheticAccount {
            account_id: account_id.to_string(),
            label: label.to_string(),
            kind,
            currency: "USD".to_string(),
        })
        .collect();

    let instruments: Vec<SyntheticInstrument> = INSTRUMENTS
        .iter()
        .map(|spec| SyntheticInstrument {
            symbol: spec.symbol.to_string(),
            name: spec.name.to_string(),
            asset_class: spec.asset_class,
            currency: "USD".to_string(),
            tick_size_cents: spec.tick_size_cents,
            point_value_cents: spec.point_value_cents,
        })
        .collect();

    let unique_orders: BTreeSet<&str> = state
        .fills
        .iter()
        .map(|fill| fill.order_id.as_str())
        .collect();

    let partial_fill_count = u32::try_from(
        state
            .fills
            .iter()
            .filter(|fill| fill.is_partial_fill())
            .count(),
    )
    .expect("count fits in u32");
    let position_reversal_count = u32::try_from(
        state
            .fills
            .iter()
            .filter(|fill| fill.is_position_reversal())
            .count(),
    )
    .expect("count fits in u32");
    let missing_fee_count = u32::try_from(
        state
            .fills
            .iter()
            .filter(|fill| fill.is_missing_fee())
            .count(),
    )
    .expect("count fits in u32");

    let summary = SyntheticDatasetSummary {
        account_count: u32::try_from(accounts.len()).expect("count fits in u32"),
        instrument_count: u32::try_from(instruments.len()).expect("count fits in u32"),
        order_count: u32::try_from(unique_orders.len()).expect("count fits in u32"),
        fill_count: u32::try_from(state.fills.len()).expect("count fits in u32"),
        partial_fill_count,
        position_reversal_count,
        missing_fee_count,
    };

    SyntheticDataset {
        schema_version: SCHEMA_VERSION,
        seed,
        start_time_utc: FIXED_START_UTC.to_string(),
        accounts,
        instruments,
        fills: state.fills,
        summary,
    }
}

/// Serializes a dataset to stable, pretty-printed UTF-8 JSON bytes with `\n`
/// line endings on every platform (including Windows).
pub fn serialize_json_bytes(dataset: &SyntheticDataset) -> Result<Vec<u8>, DemoError> {
    let mut json = serde_json::to_string_pretty(dataset)
        .map_err(|err| DemoError::Serialization(err.to_string()))?;
    json.push('\n');
    Ok(json.into_bytes())
}

fn push_csv_field(out: &mut String, field: &str) {
    if field.contains([',', '"', '\n', '\r']) {
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
    } else {
        out.push_str(field);
    }
}

/// Serializes the fills in a dataset to stable UTF-8 CSV bytes with `\n` (LF)
/// line endings on every platform (including Windows).
pub fn serialize_csv_bytes(dataset: &SyntheticDataset) -> Vec<u8> {
    let mut out = String::from(
        "fill_id,order_id,timestamp_utc,account_id,instrument,side,order_quantity,fill_quantity,remaining_quantity,execution_status,price_cents,commission_cents,fee_cents,tags\n",
    );

    for fill in &dataset.fills {
        let fee = fill
            .fee_cents
            .map(|value| value.to_string())
            .unwrap_or_default();
        let tags = fill.tags.join(";");

        let fields = [
            fill.fill_id.as_str(),
            fill.order_id.as_str(),
            fill.timestamp_utc.as_str(),
            fill.account_id.as_str(),
            fill.instrument.as_str(),
            fill.side.as_str(),
        ];

        for field in fields {
            push_csv_field(&mut out, field);
            out.push(',');
        }

        out.push_str(&format!(
            "{},{},{},{},{},{},",
            fill.order_quantity,
            fill.fill_quantity,
            fill.remaining_quantity,
            fill.execution_status.as_str(),
            fill.price_cents,
            fill.commission_cents,
        ));
        push_csv_field(&mut out, &fee);
        out.push(',');
        push_csv_field(&mut out, &tags);
        out.push('\n');
    }

    out.into_bytes()
}

/// Serializes a dataset to stable UTF-8 bytes in the requested [`OutputFormat`].
pub fn serialize_dataset(
    dataset: &SyntheticDataset,
    format: OutputFormat,
) -> Result<Vec<u8>, DemoError> {
    match format {
        OutputFormat::Json => serialize_json_bytes(dataset),
        OutputFormat::Csv => Ok(serialize_csv_bytes(dataset)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_utc_timestamps() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc_timestamp(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(
            format_utc_timestamp(FIXED_START_EPOCH_SECS),
            FIXED_START_UTC
        );
    }

    #[test]
    fn parses_output_formats_and_escapes_csv_fields() {
        assert_eq!("json".parse::<OutputFormat>(), Ok(OutputFormat::Json));
        assert_eq!("JSON".parse::<OutputFormat>(), Ok(OutputFormat::Json));
        assert_eq!("csv".parse::<OutputFormat>(), Ok(OutputFormat::Csv));
        assert_eq!(
            "xml".parse::<OutputFormat>(),
            Err(DemoError::InvalidFormat("xml".to_string()))
        );

        let mut escaped = String::new();
        push_csv_field(&mut escaped, "plain");
        assert_eq!(escaped, "plain");

        escaped.clear();
        push_csv_field(&mut escaped, "a,\"b\"");
        assert_eq!(escaped, "\"a,\"\"b\"\"\"");
    }

    #[test]
    fn same_seed_produces_byte_identical_json_and_csv() {
        let first = generate_default_dataset();
        let second = generate_dataset(DEFAULT_SEED);

        assert_eq!(first, second);

        let json_a = serialize_dataset(&first, OutputFormat::Json).expect("json serialization");
        let json_b = serialize_dataset(&second, OutputFormat::Json).expect("json serialization");
        assert_eq!(json_a, json_b);
        assert!(!json_a.contains(&b'\r'), "JSON output must use LF endings");
        assert!(json_a.ends_with(b"\n"), "JSON output must end with LF");

        let csv_a = serialize_dataset(&first, OutputFormat::Csv).expect("csv serialization");
        let csv_b = serialize_dataset(&second, OutputFormat::Csv).expect("csv serialization");
        assert_eq!(csv_a, csv_b);
        assert!(!csv_a.contains(&b'\r'), "CSV output must use LF endings");
        assert!(csv_a.ends_with(b"\n"), "CSV output must end with LF");
    }

    #[test]
    fn different_seeds_produce_different_data() {
        let dataset_a = generate_dataset(DEFAULT_SEED);
        let dataset_b = generate_dataset(DEFAULT_SEED + 1);
        let dataset_zero = generate_dataset(0);

        assert_ne!(dataset_a.fills, dataset_b.fills);
        assert_ne!(dataset_a.fills, dataset_zero.fills);
        assert_ne!(dataset_b.fills, dataset_zero.fills);

        let json_a = serialize_dataset(&dataset_a, OutputFormat::Json).expect("json");
        let json_b = serialize_dataset(&dataset_b, OutputFormat::Json).expect("json");
        assert_ne!(json_a, json_b);

        let csv_a = serialize_dataset(&dataset_a, OutputFormat::Csv).expect("csv");
        let csv_b = serialize_dataset(&dataset_b, OutputFormat::Csv).expect("csv");
        assert_ne!(csv_a, csv_b);
    }

    #[test]
    fn includes_required_accounts_fictional_instruments_and_edge_cases() {
        for seed in [0, 1, 42, DEFAULT_SEED, u64::MAX] {
            let dataset = generate_dataset(seed);

            assert_eq!(dataset.schema_version, SCHEMA_VERSION);
            assert_eq!(dataset.seed, seed);
            assert_eq!(dataset.start_time_utc, FIXED_START_UTC);

            let declared_accounts: Vec<&str> = dataset
                .accounts
                .iter()
                .map(|account| account.account_id.as_str())
                .collect();
            assert_eq!(declared_accounts, vec!["DEMO-A", "DEMO-B", "PAPER-A"]);

            let active_accounts: BTreeSet<&str> = dataset
                .fills
                .iter()
                .map(|fill| fill.account_id.as_str())
                .collect();
            assert_eq!(
                active_accounts,
                BTreeSet::from(["DEMO-A", "DEMO-B", "PAPER-A"])
            );

            let declared_instruments: BTreeSet<&str> = dataset
                .instruments
                .iter()
                .map(|inst| inst.symbol.as_str())
                .collect();
            assert_eq!(
                declared_instruments,
                BTreeSet::from(["SYN-IDX", "SYN-TEC", "SYN-MET", "SYN-EQ"])
            );

            let used_instruments: BTreeSet<&str> = dataset
                .fills
                .iter()
                .map(|fill| fill.instrument.as_str())
                .collect();
            assert_eq!(used_instruments, declared_instruments);

            // Edge case 1: partial fills (multiple fills per order_id, remaining_quantity > 0 -> 0).
            let mut fills_by_order: BTreeMap<&str, Vec<&SyntheticFill>> = BTreeMap::new();
            for fill in &dataset.fills {
                fills_by_order
                    .entry(fill.order_id.as_str())
                    .or_default()
                    .push(fill);
            }
            let partial_orders: Vec<_> = fills_by_order
                .values()
                .filter(|order_fills| order_fills.len() > 1)
                .collect();
            assert!(
                !partial_orders.is_empty(),
                "seed {seed} must include multi-fill partial orders"
            );
            for order_fills in partial_orders {
                let expected_order_qty = order_fills[0].order_quantity;
                let total_filled: u32 = order_fills.iter().map(|f| f.fill_quantity).sum();
                assert_eq!(total_filled, expected_order_qty);
                assert_eq!(order_fills[0].execution_status, ExecutionStatus::Partial);
                assert!(order_fills[0].remaining_quantity > 0);
                let last = order_fills.last().expect("non-empty order fills");
                assert_eq!(last.execution_status, ExecutionStatus::Complete);
                assert_eq!(last.remaining_quantity, 0);
            }

            // Edge case 2: explicitly constructed position reversal fills.
            let reversals: Vec<(usize, &SyntheticFill)> = dataset
                .fills
                .iter()
                .enumerate()
                .filter(|(_, fill)| fill.is_position_reversal())
                .collect();
            assert!(
                !reversals.is_empty(),
                "seed {seed} must include at least one position reversal"
            );
            for &(index, reversal_fill) in &reversals {
                assert!(index > 0, "reversal fill must follow an opening fill");
                let opening_fill = &dataset.fills[index - 1];
                assert_eq!(opening_fill.account_id, reversal_fill.account_id);
                assert_eq!(opening_fill.instrument, reversal_fill.instrument);
                assert_eq!(opening_fill.side.opposite(), reversal_fill.side);
                assert!(
                    reversal_fill.fill_quantity > opening_fill.fill_quantity,
                    "reversal fill quantity must exceed the preceding open quantity"
                );
            }

            // Edge case 3: missing fee (Some and None both represented).
            let missing_fees = dataset
                .fills
                .iter()
                .filter(|fill| fill.is_missing_fee())
                .count();
            let present_fees = dataset
                .fills
                .iter()
                .filter(|fill| fill.fee_cents.is_some())
                .count();
            assert!(
                missing_fees > 0,
                "seed {seed} must include missing fee fills"
            );
            assert!(present_fees > 0, "seed {seed} must include fills with fees");

            // Chronological ordering & non-negative cost invariants.
            let mut prev_timestamp = FIXED_START_UTC;
            for fill in &dataset.fills {
                assert!(
                    fill.timestamp_utc.as_str() > prev_timestamp,
                    "timestamps must strictly increase"
                );
                prev_timestamp = fill.timestamp_utc.as_str();

                assert!(fill.price_cents > 0);
                assert!(fill.commission_cents >= 0);
                if let Some(fee) = fill.fee_cents {
                    assert!(fee >= 0);
                }
            }

            // Summary matches actual dataset contents.
            assert_eq!(dataset.summary.account_count, 3);
            assert_eq!(dataset.summary.instrument_count, 4);
            assert_eq!(dataset.summary.fill_count as usize, dataset.fills.len());
            assert_eq!(dataset.summary.missing_fee_count as usize, missing_fees);
            assert_eq!(
                dataset.summary.position_reversal_count as usize,
                reversals.len()
            );
        }
    }

    #[test]
    fn csv_output_has_stable_header_row_count_and_empty_missing_fee_cell() {
        let dataset = generate_default_dataset();
        let csv_bytes = serialize_csv_bytes(&dataset);
        let csv_text = String::from_utf8(csv_bytes).expect("valid utf-8 csv");
        let lines: Vec<&str> = csv_text.lines().collect();

        assert_eq!(lines.len(), dataset.fills.len() + 1);
        assert_eq!(
            lines[0],
            "fill_id,order_id,timestamp_utc,account_id,instrument,side,order_quantity,fill_quantity,remaining_quantity,execution_status,price_cents,commission_cents,fee_cents,tags"
        );

        let missing_fee_rows = lines[1..]
            .iter()
            .filter(|line| {
                let cols: Vec<&str> = line.split(',').collect();
                cols.len() == 14 && cols[12].is_empty()
            })
            .count();
        assert_eq!(missing_fee_rows, dataset.summary.missing_fee_count as usize);
    }

    #[test]
    fn json_round_trips_losslessly() {
        let dataset = generate_default_dataset();
        let bytes = serialize_json_bytes(&dataset).expect("json serialization");
        let decoded: SyntheticDataset =
            serde_json::from_slice(&bytes).expect("json deserialization");
        assert_eq!(decoded, dataset);
    }
}
