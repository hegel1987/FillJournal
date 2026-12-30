//! Hand-calculated golden and property tests for Phase 6 of `filljournal-calc`:
//! realized gross/net P&L, cost allocation, missing-cost `"unknown"` states,
//! R-multiples, currency separation, exact rounding, and checked overflow errors.
//!
//! All data is synthetic and invented (`DEMO-A`, `DEMO-B`, `PAPER-A`,
//! `SYN-REV`, `SYN-IDX`, `SYN-EUR`, `SYN-JPY`, `SYN-GBP`, `SYN-MICRO`, `SYN-BOUND`).
//! Every expected golden value is calculated by hand and justified inline.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use filljournal_calc::{
    calculate_positions_and_trades, calculate_positions_and_trades_with_risks, ContractSpec,
    Decimal, Fill, LedgerError, LegRole, MonetaryAmount, PositionSide, RMultiple, Side, TradeRisk,
    TradeStatus, UtcTimestamp,
};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal literal")
}

fn ts(value: &str) -> UtcTimestamp {
    UtcTimestamp::parse_rfc3339_utc(value).expect("valid UTC timestamp")
}

fn contract(symbol: &str, instrument: &str, currency: &str, multiplier: &str) -> ContractSpec {
    ContractSpec {
        contract: symbol.to_string(),
        instrument: instrument.to_string(),
        currency: currency.to_string(),
        multiplier: dec(multiplier),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fill(
    fill_id: &str,
    sequence: Option<u64>,
    timestamp: &str,
    account_id: &str,
    contract_name: &str,
    side: Side,
    quantity: &str,
    price: &str,
    commission: Option<&str>,
    fee: Option<&str>,
) -> Fill {
    Fill {
        fill_id: fill_id.to_string(),
        order_id: None,
        sequence,
        timestamp_utc: ts(timestamp),
        account_id: account_id.to_string(),
        contract: contract_name.to_string(),
        side,
        quantity: dec(quantity),
        price: dec(price),
        commission: commission.map(dec),
        fee: fee.map(dec),
    }
}

fn make_risk(trade_id: &str, currency: &str, initial_risk: Option<&str>) -> TradeRisk {
    TradeRisk {
        trade_id: trade_id.to_string(),
        currency: currency.to_string(),
        initial_risk: initial_risk.map(dec),
    }
}

#[test]
fn golden_acceptance_synthetic_reversal_pnl_costs_and_total() {
    // Phase 6 acceptance case (synthetic reversal, multiplier = 1, currency = USD,
    // execution cost = 0.10 per contract):
    //
    // Fills:
    // 1. FILL-ACC-1 (14:30:00Z): Buy 2 @ 100
    //    - Total fill cost = 2 * 0.10 = 0.20 (modeled as commission 0.14 + fee 0.06).
    //    - Opens Long 2 @ avg 100 with open cost pool = 0.20 (0.14 comm + 0.06 fee).
    // 2. FILL-ACC-2 (14:35:00Z): Sell 3 @ 104 (reverses Long 2 -> Short 1)
    //    - Total fill cost = 3 * 0.10 = 0.30 (commission 0.21 + fee 0.09).
    //    - Closing slice (ReversalClose, qty 2 of 3, share = 2/3):
    //      - Allocated exit commission = 0.21 * 2/3 = 0.14
    //      - Allocated exit fee        = 0.09 * 2/3 = 0.06
    //      - Allocated exit cost       = 0.30 * 2/3 = 0.20
    //      - Matched entry cost        = 0.20 (entire Long 2 entry pool)
    //      - Trade 1 realized gross    = (104 - 100) * 2 * 1 = +8.00
    //      - Trade 1 realized cost     = 0.20 + 0.20 = 0.40 (0.28 comm + 0.12 fee)
    //      - Trade 1 realized net      = 8.00 - 0.40 = +7.60
    //    - Opening slice (ReversalOpen, qty 1 of 3, share = 1/3):
    //      - Allocated entry commission = 0.21 * 1/3 = 0.07
    //      - Allocated entry fee        = 0.09 * 1/3 = 0.03
    //      - Allocated entry cost       = 0.30 * 1/3 = 0.10
    //      - Opens Short 1 @ avg 104 with open cost pool = 0.10.
    // 3. FILL-ACC-3 (14:40:00Z): Buy 1 @ 101 (closes Short 1)
    //    - Total fill cost = 1 * 0.10 = 0.10 (commission 0.07 + fee 0.03).
    //    - Matched entry cost          = 0.10
    //    - Trade 2 realized gross      = (104 - 101) * 1 * 1 = +3.00
    //    - Trade 2 realized cost       = 0.10 + 0.10 = 0.20 (0.14 comm + 0.06 fee)
    //    - Trade 2 realized net        = 3.00 - 0.20 = +2.80
    //
    // Currency summary (USD):
    // - Total realized gross = 8.00 + 3.00 = 11.00
    // - Total realized cost  = 0.40 + 0.20 = 0.60 (0.42 comm + 0.18 fee)
    // - Total realized net   = 7.60 + 2.80 = 10.40

    let contracts = [contract("SYN-REV", "SYN-REV", "USD", "1")];
    let fills = vec![
        make_fill(
            "FILL-ACC-1",
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Buy,
            "2",
            "100",
            Some("0.14"),
            Some("0.06"),
        ),
        make_fill(
            "FILL-ACC-2",
            Some(2),
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Sell,
            "3",
            "104",
            Some("0.21"),
            Some("0.09"),
        ),
        make_fill(
            "FILL-ACC-3",
            Some(3),
            "2026-01-05T14:40:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Buy,
            "1",
            "101",
            Some("0.07"),
            Some("0.03"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("acceptance case ok");
    assert!(output.positions.is_empty());
    assert_eq!(output.trades.len(), 2);

    // Trade 1: Long 2 @ 100 -> 104
    let long_trade = &output.trades[0];
    assert_eq!(long_trade.trade_id, "DEMO-A:SYN-REV:1");
    assert_eq!(long_trade.currency, "USD");
    assert_eq!(long_trade.side, PositionSide::Long);
    assert_eq!(long_trade.status, TradeStatus::Closed);
    assert_eq!(long_trade.realized_gross_pnl, dec("8"));
    assert_eq!(
        long_trade.realized_commission,
        MonetaryAmount::Known(dec("0.28"))
    );
    assert_eq!(long_trade.realized_fee, MonetaryAmount::Known(dec("0.12")));
    assert_eq!(long_trade.realized_cost, MonetaryAmount::Known(dec("0.4")));
    assert_eq!(
        long_trade.realized_net_pnl,
        MonetaryAmount::Known(dec("7.6"))
    );
    assert_eq!(long_trade.open_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(long_trade.r_multiple, RMultiple::NotCalculable);
    assert!(!long_trade.has_missing_cost);
    assert!(!long_trade.has_missing_fee);

    assert_eq!(long_trade.legs.len(), 2);
    assert_eq!(long_trade.legs[0].role, LegRole::Open);
    assert_eq!(
        long_trade.legs[0].allocated_cost,
        MonetaryAmount::Known(dec("0.2"))
    );
    assert_eq!(long_trade.legs[0].realized_gross_pnl, None);
    assert_eq!(long_trade.legs[0].realized_cost, None);
    assert_eq!(long_trade.legs[0].realized_net_pnl, None);

    assert_eq!(long_trade.legs[1].role, LegRole::ReversalClose);
    assert_eq!(
        long_trade.legs[1].allocated_cost,
        MonetaryAmount::Known(dec("0.2"))
    );
    assert_eq!(
        long_trade.legs[1].matched_entry_cost,
        Some(MonetaryAmount::Known(dec("0.2")))
    );
    assert_eq!(long_trade.legs[1].realized_gross_pnl, Some(dec("8")));
    assert_eq!(
        long_trade.legs[1].realized_cost,
        Some(MonetaryAmount::Known(dec("0.4")))
    );
    assert_eq!(
        long_trade.legs[1].realized_net_pnl,
        Some(MonetaryAmount::Known(dec("7.6")))
    );

    // Trade 2: Short 1 @ 104 -> 101
    let short_trade = &output.trades[1];
    assert_eq!(short_trade.trade_id, "DEMO-A:SYN-REV:2");
    assert_eq!(short_trade.currency, "USD");
    assert_eq!(short_trade.side, PositionSide::Short);
    assert_eq!(short_trade.status, TradeStatus::Closed);
    assert_eq!(short_trade.realized_gross_pnl, dec("3"));
    assert_eq!(
        short_trade.realized_commission,
        MonetaryAmount::Known(dec("0.14"))
    );
    assert_eq!(short_trade.realized_fee, MonetaryAmount::Known(dec("0.06")));
    assert_eq!(short_trade.realized_cost, MonetaryAmount::Known(dec("0.2")));
    assert_eq!(
        short_trade.realized_net_pnl,
        MonetaryAmount::Known(dec("2.8"))
    );
    assert_eq!(short_trade.open_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(short_trade.r_multiple, RMultiple::NotCalculable);

    assert_eq!(short_trade.legs[0].role, LegRole::ReversalOpen);
    assert_eq!(
        short_trade.legs[0].allocated_cost,
        MonetaryAmount::Known(dec("0.1"))
    );
    assert_eq!(short_trade.legs[1].role, LegRole::Close);
    assert_eq!(
        short_trade.legs[1].allocated_cost,
        MonetaryAmount::Known(dec("0.1"))
    );
    assert_eq!(
        short_trade.legs[1].matched_entry_cost,
        Some(MonetaryAmount::Known(dec("0.1")))
    );
    assert_eq!(short_trade.legs[1].realized_gross_pnl, Some(dec("3")));
    assert_eq!(
        short_trade.legs[1].realized_cost,
        Some(MonetaryAmount::Known(dec("0.2")))
    );
    assert_eq!(
        short_trade.legs[1].realized_net_pnl,
        Some(MonetaryAmount::Known(dec("2.8")))
    );

    // USD summary totals
    assert_eq!(output.currency_summaries.len(), 1);
    let usd = output.currency_summary("USD").expect("USD summary");
    assert_eq!(usd.closed_trade_count, 2);
    assert_eq!(usd.open_trade_count, 0);
    assert_eq!(usd.missing_cost_trade_count, 0);
    assert_eq!(usd.realized_gross_pnl, dec("11"));
    assert_eq!(usd.realized_commission, MonetaryAmount::Known(dec("0.42")));
    assert_eq!(usd.realized_fee, MonetaryAmount::Known(dec("0.18")));
    assert_eq!(usd.realized_cost, MonetaryAmount::Known(dec("0.6")));
    assert_eq!(usd.realized_net_pnl, MonetaryAmount::Known(dec("10.4")));
    assert_eq!(usd.open_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(usd.r_calculated_trade_count, 0);
    assert_eq!(usd.total_r, RMultiple::NotCalculable);

    // Verify reversed input order produces the exact same output.
    let mut reversed = fills.clone();
    reversed.reverse();
    assert_eq!(
        calculate_positions_and_trades(&reversed, &contracts).expect("reversed ok"),
        output
    );

    // Verify identical net results when cost 0.10/contract is all-in commission with explicit 0 fee.
    let single_cost_fills = vec![
        make_fill(
            "FILL-SC-1",
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Buy,
            "2",
            "100",
            Some("0.20"),
            Some("0"),
        ),
        make_fill(
            "FILL-SC-2",
            Some(2),
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Sell,
            "3",
            "104",
            Some("0.30"),
            Some("0"),
        ),
        make_fill(
            "FILL-SC-3",
            Some(3),
            "2026-01-05T14:40:00Z",
            "DEMO-A",
            "SYN-REV",
            Side::Buy,
            "1",
            "101",
            Some("0.10"),
            Some("0"),
        ),
    ];
    let sc_out = calculate_positions_and_trades(&single_cost_fills, &contracts).expect("ok");
    assert_eq!(
        sc_out.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("7.6"))
    );
    assert_eq!(
        sc_out.trades[1].realized_net_pnl,
        MonetaryAmount::Known(dec("2.8"))
    );
    assert_eq!(
        sc_out
            .currency_summary("USD")
            .expect("USD")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("10.4"))
    );
}

#[test]
fn golden_weighted_average_multiplier_partial_close_and_scale_in_cost_allocation() {
    // Hand calculation for DEMO-A on SYN-IDX (multiplier = 5, currency = USD):
    //
    // 1. F1 (14:30:00Z): Buy 2 @ 100, comm = 1.00, fee = 0.40 (cost = 1.40)
    //    - Open Long 2 @ avg 100; open pool: comm = 1.00, fee = 0.40, cost = 1.40.
    // 2. F2 (14:31:00Z): Buy 2 @ 104, comm = 1.40, fee = 0.60 (cost = 2.00)
    //    - Open Long 4 @ avg (200 + 208)/4 = 102;
    //      open pool: comm = 2.40, fee = 1.00, cost = 3.40.
    // 3. F3 (14:32:00Z): Sell 1 @ 106 (PartialClose 1 of 4, ratio = 1/4), comm = 0.60, fee = 0.25 (cost = 0.85)
    //    - Matched entry comm = 2.40 * 1/4 = 0.60; remaining open comm = 1.80.
    //    - Matched entry fee  = 1.00 * 1/4 = 0.25; remaining open fee  = 0.75.
    //    - Matched entry cost = 3.40 * 1/4 = 0.85; remaining open cost = 2.55.
    //    - Leg 3 realized gross = (106 - 102) * 1 * 5 = +20.00.
    //    - Leg 3 realized cost  = 0.85 + 0.85 = 1.70 (1.20 comm + 0.50 fee).
    //    - Leg 3 realized net   = 20.00 - 1.70 = +18.30.
    //    - Remaining open Long 3 @ avg 102, open_cost = 2.55.
    // 4. F4 (14:33:00Z): Buy 1 @ 110 (Add 1), comm = 1.00, fee = 0.45 (cost = 1.45)
    //    - New open Long 4 @ avg (3 * 102 + 1 * 110) / 4 = 416 / 4 = 104.
    //    - Open pool: comm = 1.80 + 1.00 = 2.80, fee = 0.75 + 0.45 = 1.20, cost = 4.00.
    // 5. F5 (14:34:00Z): Sell 4 @ 101 (Close remaining 4 at a loss!), comm = 2.40, fee = 1.00 (cost = 3.40)
    //    - Matched entry cost = 4.00 (entire open pool).
    //    - Leg 5 realized gross = (101 - 104) * 4 * 5 = -60.00.
    //    - Leg 5 realized cost  = 4.00 + 3.40 = 7.40 (5.20 comm + 2.20 fee).
    //    - Leg 5 realized net   = -60.00 - 7.40 = -67.40.
    //
    // Closed Trade totals:
    // - entry_notional = (2*100 + 2*104 + 1*110) * 5 = 518 * 5 = 2590.
    // - exit_notional  = (1*106 + 4*101) * 5         = 510 * 5 = 2550.
    // - realized_gross_pnl = 20.00 + (-60.00) = -40.00 == 2550 - 2590 (exact conservation!).
    // - realized_commission = 1.20 + 5.20 = 6.40 == 1.00 + 1.40 + 0.60 + 1.00 + 2.40.
    // - realized_fee        = 0.50 + 2.20 = 2.70 == 0.40 + 0.60 + 0.25 + 0.45 + 1.00.
    // - realized_cost       = 1.70 + 7.40 = 9.10 == 6.40 + 2.70.
    // - realized_net_pnl    = -40.00 - 9.10 = -49.10 == 18.30 + (-67.40).

    let contracts = [contract("SYN-IDX", "SYN-IDX", "USD", "5")];
    let fills = vec![
        make_fill(
            "F1",
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "100",
            Some("1.00"),
            Some("0.40"),
        ),
        make_fill(
            "F2",
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "104",
            Some("1.40"),
            Some("0.60"),
        ),
        make_fill(
            "F3",
            Some(3),
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "106",
            Some("0.60"),
            Some("0.25"),
        ),
        make_fill(
            "F4",
            Some(4),
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "1",
            "110",
            Some("1.00"),
            Some("0.45"),
        ),
        make_fill(
            "F5",
            Some(5),
            "2026-01-05T14:34:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "4",
            "101",
            Some("2.40"),
            Some("1.00"),
        ),
    ];

    // Snapshot after F3 (partial close while open):
    let mid = calculate_positions_and_trades(&fills[..3], &contracts).expect("mid snapshot");
    assert_eq!(mid.positions.len(), 1);
    assert_eq!(
        mid.positions[0].open_commission,
        MonetaryAmount::Known(dec("1.8"))
    );
    assert_eq!(
        mid.positions[0].open_fee,
        MonetaryAmount::Known(dec("0.75"))
    );
    assert_eq!(
        mid.positions[0].open_cost,
        MonetaryAmount::Known(dec("2.55"))
    );
    assert_eq!(mid.trades[0].realized_gross_pnl, dec("20"));
    assert_eq!(
        mid.trades[0].realized_cost,
        MonetaryAmount::Known(dec("1.7"))
    );
    assert_eq!(
        mid.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("18.3"))
    );
    assert_eq!(mid.trades[0].open_cost, MonetaryAmount::Known(dec("2.55")));

    // Snapshot after F4 (re-add before final close):
    let after_readd =
        calculate_positions_and_trades(&fills[..4], &contracts).expect("re-add snapshot");
    assert_eq!(after_readd.positions[0].average_entry_price, dec("104"));
    assert_eq!(
        after_readd.positions[0].open_commission,
        MonetaryAmount::Known(dec("2.8"))
    );
    assert_eq!(
        after_readd.positions[0].open_fee,
        MonetaryAmount::Known(dec("1.2"))
    );
    assert_eq!(
        after_readd.positions[0].open_cost,
        MonetaryAmount::Known(dec("4"))
    );

    // Final closed snapshot:
    let closed = calculate_positions_and_trades(&fills, &contracts).expect("closed snapshot");
    assert!(closed.positions.is_empty());
    let trade = &closed.trades[0];
    assert_eq!(trade.status, TradeStatus::Closed);
    assert_eq!(trade.entry_notional, dec("2590"));
    assert_eq!(trade.exit_notional, dec("2550"));
    assert_eq!(trade.realized_gross_pnl, dec("-40"));
    assert_eq!(trade.realized_commission, MonetaryAmount::Known(dec("6.4")));
    assert_eq!(trade.realized_fee, MonetaryAmount::Known(dec("2.7")));
    assert_eq!(trade.realized_cost, MonetaryAmount::Known(dec("9.1")));
    assert_eq!(trade.realized_net_pnl, MonetaryAmount::Known(dec("-49.1")));
    assert_eq!(trade.open_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(trade.legs[2].realized_gross_pnl, Some(dec("20")));
    assert_eq!(
        trade.legs[2].realized_net_pnl,
        Some(MonetaryAmount::Known(dec("18.3")))
    );
    assert_eq!(trade.legs[4].realized_gross_pnl, Some(dec("-60")));
    assert_eq!(
        trade.legs[4].realized_net_pnl,
        Some(MonetaryAmount::Known(dec("-67.4")))
    );
}

#[test]
fn golden_missing_cost_marked_unknown_and_never_coerced_to_zero() {
    // Hand verification across all missing-cost combinations (multiplier = 1, USD):
    //
    // 1. DEMO-A / SYN-A: entry has fee = None, exit has full costs ->
    //    - gross = (105 - 100) * 2 = +10
    //    - realized_commission = Known(0.20 + 0.20) = Known(0.40)
    //    - realized_fee        = Unknown (NOT 0.06!)
    //    - realized_cost       = Unknown (NOT 0.46!)
    //    - realized_net_pnl    = Unknown (NOT 9.54 and NOT 10.00!)
    // 2. DEMO-A / SYN-B: entry has commission = None, exit has full costs ->
    //    - gross = (102 - 100) * 1 = +2
    //    - realized_commission = Unknown
    //    - realized_fee        = Known(0.05 + 0.05) = Known(0.10)
    //    - realized_cost       = Unknown
    //    - realized_net_pnl    = Unknown
    //    - has_missing_fee == false (fee WAS provided!), has_missing_cost == true!
    // 3. DEMO-B / SYN-A: explicit zero costs (Some(0), Some(0)) ->
    //    - gross = +6, realized_cost = Known(0), realized_net_pnl = Known(6)
    //    - has_missing_fee == false, has_missing_cost == false.
    // 4. PAPER-A / SYN-A: reversal where entry had missing fee, reversal fill has KNOWN costs ->
    //    - Trade 1 (closed Long 2): realized_cost = Unknown, realized_net_pnl = Unknown.
    //    - Trade 2 (closed Short 1 from reversal fill + known exit):
    //      gross = (104 - 101) * 1 = +3, cost = Known(0.10 + 0.10 = 0.20), net = Known(2.80)!
    //    - Missing fee on Trade 1 must NOT leak into Trade 2.
    // 5. PAPER-A / SYN-B: open trade with 0 exits and missing fee alongside a closed trade
    //    with known costs in EUR ->
    //    - EUR currency summary has realized_gross = +10, realized_cost = Known(0.40),
    //      realized_net = Known(9.60), open_cost = Unknown, missing_cost_trade_count = 1!

    let contracts = [
        contract("SYN-A", "SYN-A", "USD", "1"),
        contract("SYN-B", "SYN-B", "USD", "1"),
        contract("SYN-EUR-C", "SYN-EUR-C", "EUR", "1"),
        contract("SYN-EUR-O", "SYN-EUR-O", "EUR", "1"),
    ];
    let fills = vec![
        // Case 1: missing fee on entry
        make_fill(
            "MF-1",
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-A",
            Side::Buy,
            "2",
            "100",
            Some("0.20"),
            None,
        ),
        make_fill(
            "MF-2",
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-A",
            Side::Sell,
            "2",
            "105",
            Some("0.20"),
            Some("0.06"),
        ),
        // Case 2: missing commission on entry
        make_fill(
            "MC-1",
            Some(1),
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-B",
            Side::Buy,
            "1",
            "100",
            None,
            Some("0.05"),
        ),
        make_fill(
            "MC-2",
            Some(2),
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-B",
            Side::Sell,
            "1",
            "102",
            Some("0.10"),
            Some("0.05"),
        ),
        // Case 3: explicit zero costs
        make_fill(
            "ZC-1",
            Some(1),
            "2026-01-05T14:34:00Z",
            "DEMO-B",
            "SYN-A",
            Side::Buy,
            "3",
            "100",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "ZC-2",
            Some(2),
            "2026-01-05T14:35:00Z",
            "DEMO-B",
            "SYN-A",
            Side::Sell,
            "3",
            "102",
            Some("0"),
            Some("0"),
        ),
        // Case 4: reversal isolates Trade 1 missing fee from Trade 2
        make_fill(
            "RV-1",
            Some(1),
            "2026-01-05T14:36:00Z",
            "PAPER-A",
            "SYN-A",
            Side::Buy,
            "2",
            "100",
            Some("0.20"),
            None,
        ),
        make_fill(
            "RV-2",
            Some(2),
            "2026-01-05T14:37:00Z",
            "PAPER-A",
            "SYN-A",
            Side::Sell,
            "3",
            "104",
            Some("0.21"),
            Some("0.09"),
        ),
        make_fill(
            "RV-3",
            Some(3),
            "2026-01-05T14:38:00Z",
            "PAPER-A",
            "SYN-A",
            Side::Buy,
            "1",
            "101",
            Some("0.07"),
            Some("0.03"),
        ),
        // Case 5: EUR closed trade (known) + EUR open-only trade (missing fee, 0 exits)
        make_fill(
            "EUR-1",
            Some(1),
            "2026-01-05T14:40:00Z",
            "PAPER-A",
            "SYN-EUR-C",
            Side::Buy,
            "2",
            "50",
            Some("0.15"),
            Some("0.05"),
        ),
        make_fill(
            "EUR-2",
            Some(2),
            "2026-01-05T14:41:00Z",
            "PAPER-A",
            "SYN-EUR-C",
            Side::Sell,
            "2",
            "55",
            Some("0.15"),
            Some("0.05"),
        ),
        make_fill(
            "EUR-3",
            Some(1),
            "2026-01-05T14:42:00Z",
            "PAPER-A",
            "SYN-EUR-O",
            Side::Buy,
            "1",
            "80",
            Some("0.10"),
            None,
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("missing cost calc ok");

    // Case 1 checks
    let t_mf = output.trades_for("DEMO-A", "SYN-A").next().expect("MF");
    assert_eq!(t_mf.realized_gross_pnl, dec("10"));
    assert_eq!(t_mf.realized_commission, MonetaryAmount::Known(dec("0.4")));
    assert_eq!(t_mf.realized_fee, MonetaryAmount::Unknown);
    assert_eq!(t_mf.realized_cost, MonetaryAmount::Unknown);
    assert_eq!(t_mf.realized_net_pnl, MonetaryAmount::Unknown);
    assert!(t_mf.has_missing_fee);
    assert!(t_mf.has_missing_cost);
    assert_eq!(t_mf.realized_cost.to_string(), "unknown");
    assert_eq!(t_mf.realized_net_pnl.to_string(), "unknown");
    assert_eq!(
        serde_json::to_value(t_mf.realized_cost).expect("json")["state"],
        "unknown"
    );

    // Case 2 checks
    let t_mc = output.trades_for("DEMO-A", "SYN-B").next().expect("MC");
    assert_eq!(t_mc.realized_gross_pnl, dec("2"));
    assert_eq!(t_mc.realized_commission, MonetaryAmount::Unknown);
    assert_eq!(t_mc.realized_fee, MonetaryAmount::Known(dec("0.1")));
    assert_eq!(t_mc.realized_cost, MonetaryAmount::Unknown);
    assert_eq!(t_mc.realized_net_pnl, MonetaryAmount::Unknown);
    assert!(!t_mc.has_missing_fee);
    assert!(t_mc.has_missing_cost);

    // Case 3 checks (explicit zero is Known(0), never Unknown)
    let t_zc = output.trades_for("DEMO-B", "SYN-A").next().expect("ZC");
    assert_eq!(t_zc.realized_gross_pnl, dec("6"));
    assert_eq!(t_zc.realized_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(t_zc.realized_net_pnl, MonetaryAmount::Known(dec("6")));
    assert!(!t_zc.has_missing_fee);
    assert!(!t_zc.has_missing_cost);

    // Case 4 checks (reversal isolation)
    let paper_usd: Vec<_> = output.trades_for("PAPER-A", "SYN-A").collect();
    assert_eq!(paper_usd.len(), 2);
    assert_eq!(paper_usd[0].realized_gross_pnl, dec("8"));
    assert_eq!(paper_usd[0].realized_cost, MonetaryAmount::Unknown);
    assert_eq!(paper_usd[0].realized_net_pnl, MonetaryAmount::Unknown);
    assert!(paper_usd[0].has_missing_cost);

    assert_eq!(paper_usd[1].realized_gross_pnl, dec("3"));
    assert_eq!(
        paper_usd[1].realized_cost,
        MonetaryAmount::Known(dec("0.2"))
    );
    assert_eq!(
        paper_usd[1].realized_net_pnl,
        MonetaryAmount::Known(dec("2.8"))
    );
    assert!(!paper_usd[1].has_missing_cost);
    assert!(!paper_usd[1].has_missing_fee);

    // Case 5 checks (EUR closed known + open-only missing fee)
    let eur = output.currency_summary("EUR").expect("EUR summary");
    assert_eq!(eur.closed_trade_count, 1);
    assert_eq!(eur.open_trade_count, 1);
    assert_eq!(eur.missing_cost_trade_count, 1);
    assert_eq!(eur.realized_gross_pnl, dec("10"));
    assert_eq!(eur.realized_cost, MonetaryAmount::Known(dec("0.4")));
    assert_eq!(eur.realized_net_pnl, MonetaryAmount::Known(dec("9.6")));
    assert_eq!(eur.open_commission, MonetaryAmount::Known(dec("0.1")));
    assert_eq!(eur.open_fee, MonetaryAmount::Unknown);
    assert_eq!(eur.open_cost, MonetaryAmount::Unknown);

    // USD aggregate summary is Unknown because DEMO-A and PAPER-A had unknown realized costs,
    // while DEMO-B's account-currency summary stays Known(6)!
    let usd = output.currency_summary("USD").expect("USD summary");
    assert_eq!(usd.realized_gross_pnl, dec("29")); // 10 + 2 + 6 + 8 + 3
    assert_eq!(usd.realized_cost, MonetaryAmount::Unknown);
    assert_eq!(usd.realized_net_pnl, MonetaryAmount::Unknown);

    let demo_b_usd = output
        .account_currency_summary("DEMO-B", "USD")
        .expect("DEMO-B USD");
    assert_eq!(demo_b_usd.realized_gross_pnl, dec("6"));
    assert_eq!(demo_b_usd.realized_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(demo_b_usd.realized_net_pnl, MonetaryAmount::Known(dec("6")));
}

#[test]
fn golden_r_multiple_all_states_and_exact_summary_sum() {
    // Hand calculation for R = realized_net_pnl / initial_risk (all multiplier = 1, USD):
    //
    // Trade 1 (DEMO-A:SYN-1:1, Closed Long):
    //   Buy 2 @ 100 (cost 0.20), Sell 2 @ 104 (cost 0.20) -> net = +7.60.
    //   initial_risk = 4.00 -> R = 7.60 / 4.00 = +1.9.
    // Trade 2 (DEMO-A:SYN-2:1, Closed Short loss):
    //   Sell 2 @ 100 (cost 0.25), Buy 2 @ 107.50 (cost 0.25) -> gross = -15.00, cost = 0.50, net = -15.50.
    //   initial_risk = 10.00 -> R = -15.50 / 10.00 = -1.55.
    // Trade 3 (DEMO-A:SYN-3:1, Closed Breakeven):
    //   Buy 1 @ 100 (cost 0.20), Sell 1 @ 100.40 (cost 0.20) -> gross = 0.40, cost = 0.40, net = 0.
    //   initial_risk = 5.00 -> R = 0 / 5.00 = Calculated(0).
    // Trade 4 (DEMO-A:SYN-4:1, Closed, NO risk entry):
    //   Buy 1 @ 100 (cost 0.10), Sell 1 @ 105 (cost 0.10) -> net = 4.80.
    //   initial_risk = None -> R = NotCalculable (NOT 0, NOT error!).
    // Trade 5 (DEMO-A:SYN-5:1, Closed, ZERO risk):
    //   Buy 1 @ 100 (cost 0.10), Sell 1 @ 105 (cost 0.10) -> net = 4.80.
    //   initial_risk = Some(0) -> R = NotCalculable (NOT 0, NOT error!).
    // Trade 6 (DEMO-A:SYN-6:1, Open with 0 exits, positive risk = 10):
    //   Buy 1 @ 100 (cost 0.10) -> exit_qty = 0 -> R = NotCalculable!
    // Trade 7 (DEMO-A:SYN-7:1, Open with partial close, positive risk = 10):
    //   Buy 4 @ 100 (cost 0.40), Sell 2 @ 104 (cost 0.20) ->
    //   matched entry cost = 0.20, exit cost = 0.20, realized_gross = 8.00, realized_net = 7.60.
    //   initial_risk = 10.00 -> R = 7.60 / 10.00 = Calculated(0.76)!
    //
    // Currency summary USD (without missing-cost trade):
    //   r_calculated_trade_count = 4 (Trades 1, 2, 3, 7)
    //   total_r = 1.9 + (-1.55) + 0 + 0.76 = +1.11!
    //
    // Separate EUR case with positive risk = 5.00 and missing fee ->
    //   Trade 8 (DEMO-A:SYN-EUR:1): realized_net = Unknown -> R = Unknown!
    //   EUR summary total_r = Unknown!
    //
    // Separate GBP case with three 1/3 R trades ->
    //   Each trade has net = 1, risk = 3 -> each trade R = 0.3333333333333333333333333333,
    //   exact GBP summary total_r = 1/3 + 1/3 + 1/3 = Calculated(1) (no rounding drift!).

    let contracts = [
        contract("SYN-1", "SYN-1", "USD", "1"),
        contract("SYN-2", "SYN-2", "USD", "1"),
        contract("SYN-3", "SYN-3", "USD", "1"),
        contract("SYN-4", "SYN-4", "USD", "1"),
        contract("SYN-5", "SYN-5", "USD", "1"),
        contract("SYN-6", "SYN-6", "USD", "1"),
        contract("SYN-7", "SYN-7", "USD", "1"),
        contract("SYN-EUR", "SYN-EUR", "EUR", "1"),
        contract("SYN-GBP", "SYN-GBP", "GBP", "1"),
    ];

    let fills = vec![
        // Trade 1 (+1.9R)
        make_fill(
            "T1-1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-1",
            Side::Buy,
            "2",
            "100",
            Some("0.20"),
            Some("0"),
        ),
        make_fill(
            "T1-2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-1",
            Side::Sell,
            "2",
            "104",
            Some("0.20"),
            Some("0"),
        ),
        // Trade 2 (-1.55R)
        make_fill(
            "T2-1",
            Some(1),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-2",
            Side::Sell,
            "2",
            "100",
            Some("0.25"),
            Some("0"),
        ),
        make_fill(
            "T2-2",
            Some(2),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-2",
            Side::Buy,
            "2",
            "107.50",
            Some("0.25"),
            Some("0"),
        ),
        // Trade 3 (0R breakeven)
        make_fill(
            "T3-1",
            Some(1),
            "2026-01-05T14:04:00Z",
            "DEMO-A",
            "SYN-3",
            Side::Buy,
            "1",
            "100",
            Some("0.20"),
            Some("0"),
        ),
        make_fill(
            "T3-2",
            Some(2),
            "2026-01-05T14:05:00Z",
            "DEMO-A",
            "SYN-3",
            Side::Sell,
            "1",
            "100.40",
            Some("0.20"),
            Some("0"),
        ),
        // Trade 4 (missing risk)
        make_fill(
            "T4-1",
            Some(1),
            "2026-01-05T14:06:00Z",
            "DEMO-A",
            "SYN-4",
            Side::Buy,
            "1",
            "100",
            Some("0.10"),
            Some("0"),
        ),
        make_fill(
            "T4-2",
            Some(2),
            "2026-01-05T14:07:00Z",
            "DEMO-A",
            "SYN-4",
            Side::Sell,
            "1",
            "105",
            Some("0.10"),
            Some("0"),
        ),
        // Trade 5 (zero risk)
        make_fill(
            "T5-1",
            Some(1),
            "2026-01-05T14:08:00Z",
            "DEMO-A",
            "SYN-5",
            Side::Buy,
            "1",
            "100",
            Some("0.10"),
            Some("0"),
        ),
        make_fill(
            "T5-2",
            Some(2),
            "2026-01-05T14:09:00Z",
            "DEMO-A",
            "SYN-5",
            Side::Sell,
            "1",
            "105",
            Some("0.10"),
            Some("0"),
        ),
        // Trade 6 (open with 0 exits)
        make_fill(
            "T6-1",
            Some(1),
            "2026-01-05T14:10:00Z",
            "DEMO-A",
            "SYN-6",
            Side::Buy,
            "1",
            "100",
            Some("0.10"),
            Some("0"),
        ),
        // Trade 7 (open with partial close, +0.76R realized)
        make_fill(
            "T7-1",
            Some(1),
            "2026-01-05T14:11:00Z",
            "DEMO-A",
            "SYN-7",
            Side::Buy,
            "4",
            "100",
            Some("0.40"),
            Some("0"),
        ),
        make_fill(
            "T7-2",
            Some(2),
            "2026-01-05T14:12:00Z",
            "DEMO-A",
            "SYN-7",
            Side::Sell,
            "2",
            "104",
            Some("0.20"),
            Some("0"),
        ),
        // Trade 8 (EUR with missing fee and positive risk -> Unknown R)
        make_fill(
            "T8-1",
            Some(1),
            "2026-01-05T14:13:00Z",
            "DEMO-A",
            "SYN-EUR",
            Side::Buy,
            "1",
            "100",
            Some("0.10"),
            None,
        ),
        make_fill(
            "T8-2",
            Some(2),
            "2026-01-05T14:14:00Z",
            "DEMO-A",
            "SYN-EUR",
            Side::Sell,
            "1",
            "105",
            Some("0.10"),
            Some("0"),
        ),
        // GBP repeating 1/3 R x 3 -> exact sum = 1
        make_fill(
            "G1-1",
            Some(1),
            "2026-01-05T14:15:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Buy,
            "1",
            "100",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "G1-2",
            Some(2),
            "2026-01-05T14:16:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "G2-1",
            Some(3),
            "2026-01-05T14:17:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Buy,
            "1",
            "100",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "G2-2",
            Some(4),
            "2026-01-05T14:18:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "G3-1",
            Some(5),
            "2026-01-05T14:19:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Buy,
            "1",
            "100",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "G3-2",
            Some(6),
            "2026-01-05T14:20:00Z",
            "DEMO-A",
            "SYN-GBP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
    ];

    let risks = vec![
        make_risk("DEMO-A:SYN-1:1", "USD", Some("4.00")),
        make_risk("DEMO-A:SYN-2:1", "USD", Some("10.00")),
        make_risk("DEMO-A:SYN-3:1", "USD", Some("5.00")),
        // Trade 4 intentionally omitted; Trade 5 explicitly zero
        make_risk("DEMO-A:SYN-5:1", "USD", Some("0")),
        make_risk("DEMO-A:SYN-6:1", "USD", Some("10.00")),
        make_risk("DEMO-A:SYN-7:1", "USD", Some("10.00")),
        make_risk("DEMO-A:SYN-EUR:1", "EUR", Some("5.00")),
        make_risk("DEMO-A:SYN-GBP:1", "GBP", Some("3")),
        make_risk("DEMO-A:SYN-GBP:2", "GBP", Some("3")),
        make_risk("DEMO-A:SYN-GBP:3", "GBP", Some("3")),
    ];

    let output = calculate_positions_and_trades_with_risks(&fills, &contracts, &risks)
        .expect("R calculation ok");

    let by_id = |id: &str| {
        output
            .trades
            .iter()
            .find(|t| t.trade_id == id)
            .expect("trade exists")
    };

    assert_eq!(
        by_id("DEMO-A:SYN-1:1").r_multiple,
        RMultiple::Calculated(dec("1.9"))
    );
    assert_eq!(
        by_id("DEMO-A:SYN-2:1").r_multiple,
        RMultiple::Calculated(dec("-1.55"))
    );
    let breakeven_r = by_id("DEMO-A:SYN-3:1").r_multiple;
    assert_eq!(breakeven_r, RMultiple::Calculated(dec("0")));
    assert!(!breakeven_r.value().expect("zero").is_sign_negative());

    assert_eq!(by_id("DEMO-A:SYN-4:1").initial_risk, None);
    assert_eq!(by_id("DEMO-A:SYN-4:1").r_multiple, RMultiple::NotCalculable);
    assert_eq!(by_id("DEMO-A:SYN-4:1").r_multiple.value(), None);

    assert_eq!(by_id("DEMO-A:SYN-5:1").initial_risk, Some(dec("0")));
    assert_eq!(by_id("DEMO-A:SYN-5:1").r_multiple, RMultiple::NotCalculable);
    assert_eq!(
        serde_json::to_value(by_id("DEMO-A:SYN-5:1").r_multiple).expect("json")["state"],
        "notCalculable"
    );

    assert_eq!(by_id("DEMO-A:SYN-6:1").r_multiple, RMultiple::NotCalculable);
    assert_eq!(
        by_id("DEMO-A:SYN-7:1").r_multiple,
        RMultiple::Calculated(dec("0.76"))
    );

    assert_eq!(by_id("DEMO-A:SYN-EUR:1").r_multiple, RMultiple::Unknown);
    assert_eq!(
        serde_json::to_value(by_id("DEMO-A:SYN-EUR:1").r_multiple).expect("json")["state"],
        "unknown"
    );

    // Currency summaries stay completely separate: EUR, GBP, USD
    let usd = output.currency_summary("USD").expect("USD");
    assert_eq!(usd.r_calculated_trade_count, 4);
    assert_eq!(usd.total_r, RMultiple::Calculated(dec("1.11")));

    let eur = output.currency_summary("EUR").expect("EUR");
    assert_eq!(eur.r_calculated_trade_count, 0);
    assert_eq!(eur.total_r, RMultiple::Unknown);

    let gbp = output.currency_summary("GBP").expect("GBP");
    assert_eq!(gbp.r_calculated_trade_count, 3);
    assert_eq!(
        by_id("DEMO-A:SYN-GBP:1").r_multiple,
        RMultiple::Calculated(dec("0.3333333333333333333333333333"))
    );
    assert_eq!(gbp.total_r, RMultiple::Calculated(dec("1")));
}

#[test]
fn golden_separate_results_by_currency_and_account() {
    // Hand calculation across three currencies (EUR, JPY, USD) and two accounts (DEMO-A, DEMO-B):
    //
    // - DEMO-A / SYN-USD (USD, mult 2):
    //   Buy 3 @ 100 (cost 0.60), Sell 3 @ 105 (cost 0.60)
    //   -> gross = (105 - 100) * 3 * 2 = +30.00, cost = 1.20, net = +28.80, risk = 14.40 -> R = +2.
    // - DEMO-B / SYN-USD (USD, mult 2):
    //   Sell 2 @ 100 (cost 0.40), Buy 2 @ 103 (cost 0.40)
    //   -> gross = (100 - 103) * 2 * 2 = -12.00, cost = 0.80, net = -12.80, risk = 16.00 -> R = -0.8.
    // - DEMO-A / SYN-EUR (EUR, mult 5):
    //   Buy 2 @ 200 (cost 1.00), Sell 2 @ 206 (cost 1.00)
    //   -> gross = (206 - 200) * 2 * 5 = +60.00, cost = 2.00, net = +58.00, risk = 29.00 -> R = +2.
    // - DEMO-B / SYN-JPY (JPY, mult 100):
    //   Sell 1 @ 150 (cost 50), Buy 1 @ 145 (cost 50)
    //   -> gross = (150 - 145) * 1 * 100 = +500, cost = 100, net = +400, risk = None -> R = NotCalculable.
    //
    // Currency summaries (sorted alphabetically: EUR, JPY, USD; NEVER combined):
    // - EUR: gross = +60, cost = 2, net = +58, total_r = +2
    // - JPY: gross = +500, cost = 100, net = +400, total_r = NotCalculable
    // - USD: gross = 30 + (-12) = +18, cost = 1.20 + 0.80 = 2.00, net = 28.80 + (-12.80) = +16,
    //        total_r = 2 + (-0.8) = +1.2.

    let contracts = [
        contract("SYN-USD", "SYN-USD", "USD", "2"),
        contract("SYN-EUR", "SYN-EUR", "EUR", "5"),
        contract("SYN-JPY", "SYN-JPY", "JPY", "100"),
    ];
    let fills = vec![
        make_fill(
            "U-A1",
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-USD",
            Side::Buy,
            "3",
            "100",
            Some("0.45"),
            Some("0.15"),
        ),
        make_fill(
            "U-A2",
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-USD",
            Side::Sell,
            "3",
            "105",
            Some("0.45"),
            Some("0.15"),
        ),
        make_fill(
            "U-B1",
            Some(1),
            "2026-01-05T14:30:30Z",
            "DEMO-B",
            "SYN-USD",
            Side::Sell,
            "2",
            "100",
            Some("0.30"),
            Some("0.10"),
        ),
        make_fill(
            "U-B2",
            Some(2),
            "2026-01-05T14:31:30Z",
            "DEMO-B",
            "SYN-USD",
            Side::Buy,
            "2",
            "103",
            Some("0.30"),
            Some("0.10"),
        ),
        make_fill(
            "E-A1",
            Some(1),
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-EUR",
            Side::Buy,
            "2",
            "200",
            Some("0.75"),
            Some("0.25"),
        ),
        make_fill(
            "E-A2",
            Some(2),
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-EUR",
            Side::Sell,
            "2",
            "206",
            Some("0.75"),
            Some("0.25"),
        ),
        make_fill(
            "J-B1",
            Some(1),
            "2026-01-05T14:34:00Z",
            "DEMO-B",
            "SYN-JPY",
            Side::Sell,
            "1",
            "150",
            Some("40"),
            Some("10"),
        ),
        make_fill(
            "J-B2",
            Some(2),
            "2026-01-05T14:35:00Z",
            "DEMO-B",
            "SYN-JPY",
            Side::Buy,
            "1",
            "145",
            Some("40"),
            Some("10"),
        ),
    ];
    let risks = vec![
        make_risk("DEMO-A:SYN-USD:1", "USD", Some("14.40")),
        make_risk("DEMO-B:SYN-USD:1", "USD", Some("16.00")),
        make_risk("DEMO-A:SYN-EUR:1", "EUR", Some("29.00")),
    ];

    let output = calculate_positions_and_trades_with_risks(&fills, &contracts, &risks)
        .expect("multi-currency ok");

    let currencies: Vec<&str> = output
        .currency_summaries
        .iter()
        .map(|s| s.currency.as_str())
        .collect();
    assert_eq!(currencies, vec!["EUR", "JPY", "USD"]);

    let eur = output.currency_summary("EUR").expect("EUR");
    assert_eq!(eur.realized_gross_pnl, dec("60"));
    assert_eq!(eur.realized_cost, MonetaryAmount::Known(dec("2")));
    assert_eq!(eur.realized_net_pnl, MonetaryAmount::Known(dec("58")));
    assert_eq!(eur.total_r, RMultiple::Calculated(dec("2")));

    let jpy = output.currency_summary("JPY").expect("JPY");
    assert_eq!(jpy.realized_gross_pnl, dec("500"));
    assert_eq!(jpy.realized_cost, MonetaryAmount::Known(dec("100")));
    assert_eq!(jpy.realized_net_pnl, MonetaryAmount::Known(dec("400")));
    assert_eq!(jpy.total_r, RMultiple::NotCalculable);

    let usd = output.currency_summary("USD").expect("USD");
    assert_eq!(usd.realized_gross_pnl, dec("18"));
    assert_eq!(usd.realized_cost, MonetaryAmount::Known(dec("2")));
    assert_eq!(usd.realized_net_pnl, MonetaryAmount::Known(dec("16")));
    assert_eq!(usd.total_r, RMultiple::Calculated(dec("1.2")));

    let demo_a_usd = output
        .account_currency_summary("DEMO-A", "USD")
        .expect("DEMO-A USD");
    assert_eq!(
        demo_a_usd.realized_net_pnl,
        MonetaryAmount::Known(dec("28.8"))
    );
    assert_eq!(demo_a_usd.total_r, RMultiple::Calculated(dec("2")));

    let demo_b_usd = output
        .account_currency_summary("DEMO-B", "USD")
        .expect("DEMO-B USD");
    assert_eq!(
        demo_b_usd.realized_net_pnl,
        MonetaryAmount::Known(dec("-12.8"))
    );
    assert_eq!(demo_b_usd.total_r, RMultiple::Calculated(dec("-0.8")));

    assert_eq!(output.trades_in_currency("EUR").count(), 1);
    assert_eq!(output.trades_in_currency("JPY").count(), 1);
    assert_eq!(output.trades_in_currency("USD").count(), 2);
}

#[test]
fn golden_exact_rational_conservation_round_half_even_ties_and_boundary_gaps() {
    // Part 1 — Exact conservation of repeating third cost allocations:
    //   Buy 3 @ 100 (comm = 0.10, fee = 0), then 3 separate sells of 1 @ 101 (comm = 0, fee = 0).
    //   - Each partial/final exit matches 1/3 of 0.10 = 1/30 = 0.0333333333333333333333333333.
    //   - Exact trade total realized cost = 1/30 + 1/30 + 1/30 = 1/10 = 0.1 (no lost 1e-28!).
    //   - Exact trade total realized gross = 3, exact realized net = 2.9!
    let c_rep = [contract("SYN-REP", "SYN-REP", "USD", "1")];
    let rep_fills = vec![
        make_fill(
            "R1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Buy,
            "3",
            "100",
            Some("0.10"),
            Some("0"),
        ),
        make_fill(
            "R2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "R3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "R4",
            Some(4),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Sell,
            "1",
            "101",
            Some("0"),
            Some("0"),
        ),
    ];
    let rep_out = calculate_positions_and_trades(&rep_fills, &c_rep).expect("repeating thirds ok");
    let rep_trade = &rep_out.trades[0];
    assert_eq!(rep_trade.realized_gross_pnl, dec("3"));
    assert_eq!(rep_trade.realized_cost, MonetaryAmount::Known(dec("0.1")));
    assert_eq!(
        rep_trade.realized_net_pnl,
        MonetaryAmount::Known(dec("2.9"))
    );
    assert_eq!(
        rep_trade.legs[1].matched_entry_cost,
        Some(MonetaryAmount::Known(dec("0.0333333333333333333333333333")))
    );

    // Part 2 — Repeating weighted average price with exact rational P&L:
    //   Buy 1 @ 100, Buy 2 @ 101 -> exact avg = 302/3 (mult = 3).
    //   Sell 1 @ 105 -> exact gross = (105 - 302/3) * 1 * 3 = 13 (exact integer, no drift!).
    let c_mult3 = [contract("SYN-M3", "SYN-M3", "USD", "3")];
    let m3_fills = vec![
        make_fill(
            "M3-1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-M3",
            Side::Buy,
            "1",
            "100",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "M3-2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-M3",
            Side::Buy,
            "2",
            "101",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "M3-3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-M3",
            Side::Sell,
            "1",
            "105",
            Some("0"),
            Some("0"),
        ),
    ];
    let m3_out = calculate_positions_and_trades(&m3_fills, &c_mult3).expect("mult 3 ok");
    assert_eq!(m3_out.trades[0].realized_gross_pnl, dec("13"));
    assert_eq!(
        m3_out.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("13"))
    );

    // Part 3 — Exact round-half-even ties on positive and negative R at scale 28:
    //   Contract SYN-MICRO has multiplier = 1e-6.
    //   - Trade 1 (Long): qty 1e-10, buy @ 1e-10, sell @ 2e-10, 0 cost ->
    //     net = +1e-26; initial_risk = 200 -> exact R = +0.5e-28 -> ties to even 0!
    //   - Trade 2 (Long): qty 3e-10, buy @ 1e-10, sell @ 2e-10, 0 cost ->
    //     net = +3e-26; initial_risk = 200 -> exact R = +1.5e-28 -> ties to even +2e-28!
    //   - Trade 3 (Long loss): qty 1e-10, buy @ 2e-10, sell @ 1e-10, 0 cost ->
    //     net = -1e-26; initial_risk = 200 -> exact R = -0.5e-28 -> ties to canonical +0 (never -0)!
    //   - Trade 4 (Long loss): qty 3e-10, buy @ 2e-10, sell @ 1e-10, 0 cost ->
    //     net = -3e-26; initial_risk = 200 -> exact R = -1.5e-28 -> ties to even -2e-28!
    let c_micro = [contract("SYN-MICRO", "SYN-MICRO", "USD", "0.000001")];
    let tie_fills = vec![
        make_fill(
            "TIE-1A",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000001",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-1B",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000001",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-2A",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000003",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-2B",
            Some(4),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000003",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-3A",
            Some(5),
            "2026-01-05T14:04:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000001",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-3B",
            Some(6),
            "2026-01-05T14:05:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000001",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-4A",
            Some(7),
            "2026-01-05T14:06:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000003",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "TIE-4B",
            Some(8),
            "2026-01-05T14:07:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000003",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
    ];
    let tie_risks = vec![
        make_risk("DEMO-A:SYN-MICRO:1", "USD", Some("200")),
        make_risk("DEMO-A:SYN-MICRO:2", "USD", Some("200")),
        make_risk("DEMO-A:SYN-MICRO:3", "USD", Some("200")),
        make_risk("DEMO-A:SYN-MICRO:4", "USD", Some("200")),
    ];
    let tie_out = calculate_positions_and_trades_with_risks(&tie_fills, &c_micro, &tie_risks)
        .expect("ties ok");
    assert_eq!(
        tie_out.trades[0].r_multiple,
        RMultiple::Calculated(dec("0"))
    );
    assert_eq!(
        tie_out.trades[1].r_multiple,
        RMultiple::Calculated(dec("0.0000000000000000000000000002"))
    );
    let neg_zero_tie = tie_out.trades[2].r_multiple;
    assert_eq!(neg_zero_tie, RMultiple::Calculated(dec("0")));
    assert!(!neg_zero_tie.value().expect("zero").is_sign_negative());
    assert_eq!(
        tie_out.trades[3].r_multiple,
        RMultiple::Calculated(dec("-0.0000000000000000000000000002"))
    );
    // Exact sum of R across all 4 trades: (+0.5 + 1.5 - 0.5 - 1.5)e-28 = 0 exactly.
    assert_eq!(
        tie_out.currency_summary("USD").expect("USD").total_r,
        RMultiple::Calculated(dec("0"))
    );

    // Part 4 — Mantissa-boundary gap rounding on positive and negative realized P&L:
    //   qty = 28147.4976710656 (= 2^48 / 10^10), price delta = 28147.4976710656, mult = 1.
    //   Exact P&L magnitude = 2^96 / 10^20 = 792281625.14264337593543950336.
    //   Nearest representable Decimal is 792281625.14264337593543950335 (distance 1e-20 vs 4e-20).
    let c_bound = [contract("SYN-BOUND", "SYN-BOUND", "USD", "1")];
    let bound_fills = vec![
        // Positive Long P&L
        make_fill(
            "B1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-BOUND",
            Side::Buy,
            "28147.4976710656",
            "1000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "B2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-BOUND",
            Side::Sell,
            "28147.4976710656",
            "29147.4976710656",
            Some("0"),
            Some("0"),
        ),
        // Negative Long P&L (exact negation)
        make_fill(
            "B3",
            Some(1),
            "2026-01-05T14:02:00Z",
            "DEMO-B",
            "SYN-BOUND",
            Side::Buy,
            "28147.4976710656",
            "29147.4976710656",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "B4",
            Some(2),
            "2026-01-05T14:03:00Z",
            "DEMO-B",
            "SYN-BOUND",
            Side::Sell,
            "28147.4976710656",
            "1000",
            Some("0"),
            Some("0"),
        ),
    ];
    let bound_out =
        calculate_positions_and_trades(&bound_fills, &c_bound).expect("boundary gap ok");
    assert_eq!(
        bound_out.trades[0].realized_gross_pnl,
        dec("792281625.14264337593543950335")
    );
    assert_eq!(
        bound_out.trades[1].realized_gross_pnl,
        dec("-792281625.14264337593543950335")
    );
    // Exact rational sum of +2^96/10^20 and -2^96/10^20 cancels to exact 0.
    assert_eq!(
        bound_out
            .currency_summary("USD")
            .expect("USD")
            .realized_gross_pnl,
        dec("0")
    );
}

#[test]
fn golden_r_multiple_overflow_returns_explicit_error_naming_fill_and_field() {
    // All inputs are strictly within intake bounds:
    //   qty = 1e9, buy @ 1, sell @ 1e9, mult = 1e5 ->
    //   realized_gross_pnl = (1e9 - 1) * 1e9 * 1e5 = 99_999_999_900_000_000_000_000 (~1e23, fits!).
    //   initial_risk = 0.0000000001 (1e-10, within scale <= 10).
    //   Exact R = ~1e23 / 1e-10 = ~1e33 > Decimal::MAX (~7.9228e28).
    // Must return ArithmeticOverflow identifying the closing fill and "r_multiple",
    // never saturating or clamping to Decimal::MAX / Decimal::MIN.

    let contracts = [contract("SYN-BIG", "SYN-BIG", "USD", "100000")];

    // Positive R overflow
    let pos_fills = vec![
        make_fill(
            "OVF-OPEN",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Buy,
            "1000000000",
            "1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "OVF-EXIT",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "1000000000",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
    ];
    let risks = vec![make_risk("DEMO-A:SYN-BIG:1", "USD", Some("0.0000000001"))];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&pos_fills, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BIG".to_string(),
            fill_id: "OVF-EXIT".to_string(),
            field: "r_multiple",
        })
    );

    // Negative R overflow (losing trade with tiny risk -> < Decimal::MIN)
    let neg_fills = vec![
        make_fill(
            "NEG-OPEN",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Buy,
            "1000000000",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "NEG-EXIT",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "1000000000",
            "1",
            Some("0"),
            Some("0"),
        ),
    ];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&neg_fills, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BIG".to_string(),
            fill_id: "NEG-EXIT".to_string(),
            field: "r_multiple",
        })
    );
}

#[test]
fn golden_intermediate_r_overflow_on_partial_close_attributed_to_offending_fill() {
    // Regression golden test for intermediate realized R overflow on a partial close:
    //
    // Contract: SYN-BIG (USD, multiplier = 100,000), initial_risk = 0.0000000001 (1e-10),
    // explicit zero costs (commission = 0, fee = 0).
    //
    // Case A (exact reproduction where F3's loss would otherwise cancel F2's overflow to 0):
    //   - F1 (14:00:00Z): Buy 400,000 @ 500,000,000
    //     - Entry notional = 400,000 * 500,000,000 * 100,000 = 2e19 (fits in Decimal).
    //   - F2 (14:01:00Z): Sell 200,000 @ 999,999,999 (PartialClose)
    //     - Realized gross/net = (999,999,999 - 500,000,000) * 200,000 * 100,000
    //                          = 499,999,999 * 2e10 = 9,999,999,980,000,000,000 (~1e19, fits).
    //     - Realized R         = 9,999,999,980,000,000,000 / 1e-10
    //                          = 99,999,999,800,000,000,000,000,000,000 (~1e29)
    //                          > Decimal::MAX (79,228,162,514,264,337,593,543,950,335).
    //   - F3 (14:02:00Z): Sell 200,000 @ 1 (Close, -9,999,999,980,000,000,000 gross/net)
    //     - Would sum with F2 to exact 0 net / 0 R if intermediate R were not checked!
    //   Expected: ArithmeticOverflow at F2 on field "r_multiple" (never Ok(Calculated(0))).
    //
    // Case B (F3 @ 1,000,000,000 also exceeds capacity):
    //   - Must STILL attribute the overflow to F2 (not F3).
    //
    // Case C (two partial closes each individually 5e28 R, cumulative 1e29 R at F3,
    //         followed by a cancelling loss at F4):
    //   - F1: Buy 300,000 @ 500,000,000
    //   - F2: Sell 100,000 @ 1,000,000,000 -> leg R = +5e28, cumulative R = +5e28 (fits!)
    //   - F3: Sell 100,000 @ 1,000,000,000 -> leg R = +5e28 (fits!), cumulative R = +1e29 > MAX!
    //   - F4: Sell 100,000 @ 1             -> leg R = -4.99999999e28 (would cancel back to ~5e28!)
    //   Expected: ArithmeticOverflow at F3 on field "r_multiple".

    let contracts = [contract("SYN-BIG", "SYN-BIG", "USD", "100000")];
    let risks = [make_risk("DEMO-A:SYN-BIG:1", "USD", Some("0.0000000001"))];

    // Case A: F3 cancels F2's net P&L back to 0, yet F2 must fail immediately.
    let fills_cancel = vec![
        make_fill(
            "F1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Buy,
            "400000",
            "500000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "200000",
            "999999999",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "200000",
            "1",
            Some("0"),
            Some("0"),
        ),
    ];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_cancel, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BIG".to_string(),
            fill_id: "F2".to_string(),
            field: "r_multiple",
        })
    );

    // Case B: F3 at 1,000,000,000 must still attribute the overflow to F2 (not F3).
    let mut fills_both_high = fills_cancel.clone();
    fills_both_high[2].price = dec("1000000000");
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_both_high, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BIG".to_string(),
            fill_id: "F2".to_string(),
            field: "r_multiple",
        })
    );

    // Case C: Cumulative intermediate trade R crosses Decimal::MAX at F3 while each
    // individual partial close fits (5e28 each); trailing cancelling F4 cannot mask F3.
    let fills_cumulative = vec![
        make_fill(
            "F1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Buy,
            "300000",
            "500000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "100000",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "100000",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F4",
            Some(4),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-BIG",
            Side::Sell,
            "100000",
            "1",
            Some("0"),
            Some("0"),
        ),
    ];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_cumulative, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-BIG".to_string(),
            fill_id: "F3".to_string(),
            field: "r_multiple",
        })
    );
}

#[test]
fn golden_summary_overflow_follows_realization_order_not_opening_order() {
    // Regression golden test for summary accumulation order:
    //
    // Same account (DEMO-A), same currency (USD), multiplier = 100,000,
    // initial_risk = 0.0000000001 (1e-10) per trade, explicit zero costs:
    //
    // Case A (exact reproduction: X opens first, Y closes first, X closes second):
    //   - F1 (14:00:00Z): contract SYN-X Buy  100,000 @ 1 (opens DEMO-A:SYN-X:1)
    //   - F2 (14:01:00Z): contract SYN-Y Buy  100,000 @ 1 (opens DEMO-A:SYN-Y:1)
    //   - F3 (14:02:00Z): contract SYN-Y Sell 100,000 @ 500,000,001
    //     -> closes Y first: gross/net = 500,000,000 * 100,000 * 100,000 = 5e18,
    //        R = 5e18 / 1e-10 = 5e28 (fits in Decimal::MAX ~7.9228e28!).
    //   - F4 (14:03:00Z): contract SYN-X Sell 100,000 @ 500,000,001
    //     -> closes X second: realizes another 5e28 R -> combined (DEMO-A, USD)
    //        total R = 5e28 + 5e28 = 1e29 > Decimal::MAX!
    //   Expected: ArithmeticOverflow at F4 on contract SYN-X, field "account_currency_total_r"
    //   (NOT F3 on contract SYN-Y), invariant across fill permutations.
    //
    // Case B (interleaved partial close on X at F3, close on Y at F4 pushing summary to 1e29 R,
    //         followed by cancelling loss close on X at F5):
    //   - F1 (14:00:00Z): SYN-X Buy  200,000 @ 500,000,000
    //   - F2 (14:01:00Z): SYN-Y Buy  100,000 @ 1
    //   - F3 (14:02:00Z): SYN-X Sell 100,000 @ 1,000,000,000 -> realizes +5e28 R (fits!)
    //   - F4 (14:03:00Z): SYN-Y Sell 100,000 @ 500,000,001   -> realizes +5e28 R ->
    //     combined (DEMO-A, USD) R = 1e29 > Decimal::MAX!
    //   - F5 (14:04:00Z): SYN-X Sell 100,000 @ 1             -> would cancel X back to ~0 R!
    //   Expected: ArithmeticOverflow at F4 on contract SYN-Y, field "account_currency_total_r".

    let contracts = [
        contract("SYN-X", "SYN-X", "USD", "100000"),
        contract("SYN-Y", "SYN-Y", "USD", "100000"),
    ];
    let risks = [
        make_risk("DEMO-A:SYN-X:1", "USD", Some("0.0000000001")),
        make_risk("DEMO-A:SYN-Y:1", "USD", Some("0.0000000001")),
    ];

    // Case A: X opens first (F1), Y realizes first (F3), X pushes summary over MAX at F4.
    let fills_a = vec![
        make_fill(
            "F1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-X",
            Side::Buy,
            "100000",
            "1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-Y",
            Side::Buy,
            "100000",
            "1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-Y",
            Side::Sell,
            "100000",
            "500000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F4",
            Some(4),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-X",
            Side::Sell,
            "100000",
            "500000001",
            Some("0"),
            Some("0"),
        ),
    ];
    let expected_a = Err(LedgerError::ArithmeticOverflow {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-X".to_string(),
        fill_id: "F4".to_string(),
        field: "account_currency_total_r",
    });
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_a, &contracts, &risks),
        expected_a
    );
    // Input permutation invariance: reversed fills must produce the exact same F4 attribution.
    let mut fills_a_rev = fills_a.clone();
    fills_a_rev.reverse();
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_a_rev, &contracts, &risks),
        expected_a
    );

    // Case B: Interleaved partial close on X (+5e28 R at F3), then close on Y (+5e28 R at F4)
    // overflows at F4 despite X later losing ~5e28 R at F5.
    let fills_b = vec![
        make_fill(
            "F1",
            Some(1),
            "2026-01-05T14:00:00Z",
            "DEMO-A",
            "SYN-X",
            Side::Buy,
            "200000",
            "500000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F2",
            Some(2),
            "2026-01-05T14:01:00Z",
            "DEMO-A",
            "SYN-Y",
            Side::Buy,
            "100000",
            "1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F3",
            Some(3),
            "2026-01-05T14:02:00Z",
            "DEMO-A",
            "SYN-X",
            Side::Sell,
            "100000",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F4",
            Some(4),
            "2026-01-05T14:03:00Z",
            "DEMO-A",
            "SYN-Y",
            Side::Sell,
            "100000",
            "500000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "F5",
            Some(5),
            "2026-01-05T14:04:00Z",
            "DEMO-A",
            "SYN-X",
            Side::Sell,
            "100000",
            "1",
            Some("0"),
            Some("0"),
        ),
    ];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_b, &contracts, &risks),
        Err(LedgerError::ArithmeticOverflow {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-Y".to_string(),
            fill_id: "F4".to_string(),
            field: "account_currency_total_r",
        })
    );

    // Case C: Summary overflow at F4 (14:03:00Z) must be reported before a later
    // per-trade R overflow on SYN-X at F6 (14:05:00Z), proving global chronological order.
    let mut fills_c = fills_a;
    fills_c.push(make_fill(
        "F5",
        Some(5),
        "2026-01-05T14:04:00Z",
        "DEMO-A",
        "SYN-X",
        Side::Buy,
        "200000",
        "1",
        Some("0"),
        Some("0"),
    ));
    fills_c.push(make_fill(
        "F6",
        Some(6),
        "2026-01-05T14:05:00Z",
        "DEMO-A",
        "SYN-X",
        Side::Sell,
        "200000",
        "500000001",
        Some("0"),
        Some("0"),
    ));
    let risks_c = [
        make_risk("DEMO-A:SYN-X:1", "USD", Some("0.0000000001")),
        make_risk("DEMO-A:SYN-X:2", "USD", Some("0.0000000001")),
        make_risk("DEMO-A:SYN-Y:1", "USD", Some("0.0000000001")),
    ];
    assert_eq!(
        calculate_positions_and_trades_with_risks(&fills_c, &contracts, &risks_c),
        expected_a
    );
}

#[test]
fn property_pnl_cost_conservation_r_and_currency_isolation() {
    use num_bigint::BigUint as RefBigUint;

    const MAX_M: u128 = 79_228_162_514_264_337_593_543_950_335;

    fn dec_to_rat(d: Decimal) -> (bool, RefBigUint, RefBigUint) {
        let norm = d.normalize();
        if norm.is_zero() {
            return (false, RefBigUint::from(0_u32), RefBigUint::from(1_u32));
        }
        (
            norm.is_sign_negative(),
            RefBigUint::from(norm.mantissa().unsigned_abs()),
            RefBigUint::from(10_u32).pow(norm.scale()),
        )
    }

    fn max_scale_mantissa(d: Decimal) -> u128 {
        let mut m = d.mantissa().unsigned_abs();
        if m == 0 {
            return 0;
        }
        let mut s = d.scale();
        while s < 28 && m <= MAX_M / 10 {
            m *= 10;
            s += 1;
        }
        m
    }

    fn ref_nearest_signed(negative: bool, num: &RefBigUint, den: &RefBigUint) -> Decimal {
        let max_m_ref = RefBigUint::from(MAX_M);
        let ten = RefBigUint::from(10_u32);
        let mut pow10 = Vec::with_capacity(29);
        pow10.push(RefBigUint::from(1_u32));
        for _ in 0..28 {
            pow10.push(pow10.last().expect("non-empty") * &ten);
        }

        let mut candidates: BTreeMap<RefBigUint, Decimal> = BTreeMap::new();
        for s in 0..=28_u32 {
            let q = (num * &pow10[s as usize]) / den;
            let scale_to_28 = &pow10[(28 - s) as usize];
            let mut push = |m: u128| {
                let d =
                    Decimal::from_i128_with_scale(i128::try_from(m).expect("i128"), s).normalize();
                candidates.insert(RefBigUint::from(m) * scale_to_28, d);
            };
            if q <= max_m_ref {
                let q_u128 = u128::try_from(&q).expect("fits u128");
                push(q_u128);
                if q_u128 < MAX_M {
                    push(q_u128 + 1);
                }
            } else {
                push(MAX_M);
            }
        }

        let target = num * &pow10[28];
        let mut best_dist: Option<RefBigUint> = None;
        let mut winners = Vec::new();
        for (scaled_28, cand) in candidates {
            let cand_scaled = scaled_28 * den;
            let dist = if target >= cand_scaled {
                &target - &cand_scaled
            } else {
                &cand_scaled - &target
            };
            match &best_dist {
                None => {
                    best_dist = Some(dist);
                    winners.clear();
                    winners.push(cand);
                }
                Some(best) => match dist.cmp(best) {
                    Ordering::Less => {
                        best_dist = Some(dist);
                        winners.clear();
                        winners.push(cand);
                    }
                    Ordering::Equal => winners.push(cand),
                    Ordering::Greater => {}
                },
            }
        }
        let mag = match winners.as_slice() {
            [only] => *only,
            [lo, hi] => {
                if max_scale_mantissa(*lo) % 2 == 0 {
                    *lo
                } else {
                    *hi
                }
            }
            _ => panic!("expected 1 or 2 winners"),
        };
        if mag.is_zero() {
            Decimal::ZERO
        } else if negative {
            let mut neg = mag;
            neg.set_sign_negative(true);
            neg.normalize()
        } else {
            mag
        }
    }

    let contracts = [
        contract("SYN-IDX", "SYN-IDX", "USD", "5"),
        contract("SYN-EUR", "SYN-EUR", "EUR", "2"),
        contract("SYN-GBP", "SYN-GBP", "GBP", "1"),
    ];
    let accounts = ["DEMO-A", "DEMO-B"];
    let qtys = ["1", "2", "3", "0.5", "1.25"];
    let prices = ["98.5", "100", "101.25", "104.5", "107"];
    let comms = [Some("0"), Some("0.15"), Some("0.33"), None];
    let fees = [Some("0"), Some("0.07"), Some("0.11"), None];
    let risk_choices = [None, Some("0"), Some("3"), Some("10"), Some("25.5")];

    let mut state: u64 = 0x2026_0606_5EED_0001;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };

    for case in 0..250usize {
        let count = (next_u64() as usize % 14) + 2;
        let mut fills = Vec::with_capacity(count);
        for i in 0..count {
            let acct = accounts[(next_u64() as usize) % accounts.len()];
            let spec = &contracts[(next_u64() as usize) % contracts.len()];
            let side = if (next_u64() & 1) == 0 {
                Side::Buy
            } else {
                Side::Sell
            };
            let qty = qtys[(next_u64() as usize) % qtys.len()];
            let price = prices[(next_u64() as usize) % prices.len()];
            // Keep most fills known so both known and unknown paths are thoroughly exercised.
            let comm = if (next_u64() % 10) == 0 {
                comms[3]
            } else {
                comms[(next_u64() as usize) % 3]
            };
            let fee = if (next_u64() % 10) == 0 {
                fees[3]
            } else {
                fees[(next_u64() as usize) % 3]
            };
            fills.push(make_fill(
                &format!("P6-{case}-{i}"),
                Some(i as u64),
                &format!("2026-01-05T14:{:02}:{:02}Z", i / 60, i % 60),
                acct,
                &spec.contract,
                side,
                qty,
                price,
                comm,
                fee,
            ));
        }

        // First run without risks to discover reconstructed trade IDs, then attach random risks.
        let base_no_risk =
            calculate_positions_and_trades(&fills, &contracts).expect("valid bounded fills");
        let mut risks = Vec::new();
        for trade in &base_no_risk.trades {
            let chosen = risk_choices[(next_u64() as usize) % risk_choices.len()];
            if let Some(r_str) = chosen {
                risks.push(make_risk(&trade.trade_id, &trade.currency, Some(r_str)));
            } else if (next_u64() & 1) == 0 {
                risks.push(make_risk(&trade.trade_id, &trade.currency, None));
            }
        }

        let output = calculate_positions_and_trades_with_risks(&fills, &contracts, &risks)
            .expect("with risks ok");

        // 1. Permutation invariance.
        let mut reversed_fills = fills.clone();
        reversed_fills.reverse();
        let mut reversed_risks = risks.clone();
        reversed_risks.reverse();
        assert_eq!(
            calculate_positions_and_trades_with_risks(&reversed_fills, &contracts, &reversed_risks)
                .expect("reversed ok"),
            output
        );

        // 2. Trade-level invariants.
        for trade in &output.trades {
            // Closed-trade gross P&L matches exact (exit_notional - entry_notional) for Long
            // and (entry_notional - exit_notional) for Short.
            if trade.status == TradeStatus::Closed {
                let expected_gross = match trade.side {
                    PositionSide::Long => trade.exit_notional - trade.entry_notional,
                    PositionSide::Short => trade.entry_notional - trade.exit_notional,
                };
                assert_eq!(
                    trade.realized_gross_pnl, expected_gross,
                    "case {case}: closed trade gross must equal signed notional difference"
                );
                assert_eq!(trade.open_cost, MonetaryAmount::Known(Decimal::ZERO));
            }

            // Missing cost propagation on closed trades:
            if trade.status == TradeStatus::Closed && trade.has_missing_cost {
                assert_eq!(trade.realized_cost, MonetaryAmount::Unknown);
                assert_eq!(trade.realized_net_pnl, MonetaryAmount::Unknown);
            }

            // R-multiple invariants against independent num_bigint oracle:
            if trade.exit_quantity.is_zero() {
                assert_eq!(trade.r_multiple, RMultiple::NotCalculable);
            } else {
                match trade.initial_risk {
                    None => assert_eq!(trade.r_multiple, RMultiple::NotCalculable),
                    Some(r) if r.is_zero() => {
                        assert_eq!(trade.r_multiple, RMultiple::NotCalculable)
                    }
                    Some(r) => match trade.realized_net_pnl {
                        MonetaryAmount::Unknown => {
                            assert_eq!(trade.r_multiple, RMultiple::Unknown);
                        }
                        MonetaryAmount::Known(net) => {
                            // Verify against oracle when net is exact (true for finite-scale trades).
                            if trade.realized_cost.is_known() {
                                let (neg, nn, nd) = dec_to_rat(net);
                                let (_, rn, rd) = dec_to_rat(r);
                                let oracle_r = ref_nearest_signed(neg, &(nn * rd), &(nd * rn));
                                // When trade had no repeating cost split, net is exact Decimal so
                                // trade.r_multiple matches oracle_r directly (within 1e-26 if repeating).
                                let actual_r = trade.r_multiple.value().expect("calculated R");
                                assert!(
                                    (actual_r - oracle_r).abs()
                                        <= dec("0.000000000000000000000001"),
                                    "case {case}: R mismatch actual={actual_r} oracle={oracle_r}"
                                );
                            }
                        }
                    },
                }
            }
        }

        // 3. Currency separation & exact conservation of known costs across all fills per currency.
        let mut seen_currencies = BTreeSet::new();
        for summary in &output.currency_summaries {
            assert!(seen_currencies.insert(summary.currency.clone()));
            let cur_trades: Vec<_> = output.trades_in_currency(&summary.currency).collect();
            let expected_closed = cur_trades
                .iter()
                .filter(|t| t.status == TradeStatus::Closed)
                .count() as u64;
            let expected_open = cur_trades
                .iter()
                .filter(|t| t.status == TradeStatus::Open)
                .count() as u64;
            assert_eq!(summary.closed_trade_count, expected_closed);
            assert_eq!(summary.open_trade_count, expected_open);

            // If ANY trade in this currency has Unknown realized cost, the currency summary
            // MUST report Unknown realized cost and Unknown realized net P&L.
            if cur_trades.iter().any(|t| t.realized_cost.is_unknown()) {
                assert_eq!(summary.realized_cost, MonetaryAmount::Unknown);
                assert_eq!(summary.realized_net_pnl, MonetaryAmount::Unknown);
            } else {
                // All trades in this currency have known realized costs:
                // check total fill costs in this currency == realized_cost + open_cost!
                let all_fills_known = fills
                    .iter()
                    .filter(|f| {
                        contracts
                            .iter()
                            .find(|c| c.contract == f.contract)
                            .expect("contract")
                            .currency
                            == summary.currency
                    })
                    .all(|f| f.commission.is_some() && f.fee.is_some());
                if all_fills_known {
                    let raw_fill_cost_sum: Decimal = fills
                        .iter()
                        .filter(|f| {
                            contracts
                                .iter()
                                .find(|c| c.contract == f.contract)
                                .expect("contract")
                                .currency
                                == summary.currency
                        })
                        .map(|f| f.commission.unwrap() + f.fee.unwrap())
                        .sum();
                    let realized = summary.realized_cost.value().expect("known realized cost");
                    let open = summary.open_cost.value().expect("known open cost");
                    assert_eq!(
                        (realized + open).normalize(),
                        raw_fill_cost_sum.normalize(),
                        "case {case} currency {}: realized + open cost must conserve total fill costs",
                        summary.currency
                    );
                }
            }
        }
    }
}

#[test]
fn property_zero_tolerance_reversal_net_and_r_match_num_bigint_oracle() {
    // Zero-tolerance oracle property test over 150 randomized synthetic reversal
    // sequences (Buy q1 @ p1, Sell q1 + q2 @ p2, Buy q2 @ p3) with arbitrary
    // multipliers, costs, and initial risks: computes exact Long net, Short net,
    // total net, Long R, Short R, and total R directly in `num_bigint::BigUint`
    // and asserts bit-for-bit equality (`assert_eq!`) with `filljournal-calc`.
    use num_bigint::BigUint as RefBigUint;

    const MAX_M: u128 = 79_228_162_514_264_337_593_543_950_335;

    #[derive(Clone)]
    struct RefSignedRat {
        neg: bool,
        num: RefBigUint,
        den: RefBigUint,
    }

    impl RefSignedRat {
        fn from_dec(d: Decimal) -> Self {
            let norm = d.normalize();
            if norm.is_zero() {
                return Self {
                    neg: false,
                    num: RefBigUint::from(0_u32),
                    den: RefBigUint::from(1_u32),
                };
            }
            Self {
                neg: norm.is_sign_negative(),
                num: RefBigUint::from(norm.mantissa().unsigned_abs()),
                den: RefBigUint::from(10_u32).pow(norm.scale()),
            }
        }

        fn add(&self, rhs: &Self) -> Self {
            let lhs_scaled = &self.num * &rhs.den;
            let rhs_scaled = &rhs.num * &self.den;
            let den = &self.den * &rhs.den;
            if self.neg == rhs.neg {
                let num = lhs_scaled + rhs_scaled;
                Self {
                    neg: if num == RefBigUint::from(0_u32) {
                        false
                    } else {
                        self.neg
                    },
                    num,
                    den,
                }
            } else if lhs_scaled >= rhs_scaled {
                let num = lhs_scaled - rhs_scaled;
                Self {
                    neg: if num == RefBigUint::from(0_u32) {
                        false
                    } else {
                        self.neg
                    },
                    num,
                    den,
                }
            } else {
                let num = rhs_scaled - lhs_scaled;
                Self {
                    neg: rhs.neg,
                    num,
                    den,
                }
            }
        }

        fn sub(&self, rhs: &Self) -> Self {
            self.add(&Self {
                neg: if rhs.num == RefBigUint::from(0_u32) {
                    false
                } else {
                    !rhs.neg
                },
                num: rhs.num.clone(),
                den: rhs.den.clone(),
            })
        }

        fn mul(&self, rhs: &Self) -> Self {
            let num = &self.num * &rhs.num;
            let den = &self.den * &rhs.den;
            Self {
                neg: if num == RefBigUint::from(0_u32) {
                    false
                } else {
                    self.neg ^ rhs.neg
                },
                num,
                den,
            }
        }

        fn div(&self, rhs: &Self) -> Self {
            assert!(rhs.num > RefBigUint::from(0_u32));
            let num = &self.num * &rhs.den;
            let den = &self.den * &rhs.num;
            Self {
                neg: if num == RefBigUint::from(0_u32) {
                    false
                } else {
                    self.neg ^ rhs.neg
                },
                num,
                den,
            }
        }

        fn to_nearest_decimal(&self) -> Decimal {
            let max_m_ref = RefBigUint::from(MAX_M);
            let ten = RefBigUint::from(10_u32);
            let mut pow10 = Vec::with_capacity(29);
            pow10.push(RefBigUint::from(1_u32));
            for _ in 0..28 {
                pow10.push(pow10.last().expect("non-empty") * &ten);
            }
            let mut candidates: BTreeMap<RefBigUint, Decimal> = BTreeMap::new();
            for s in 0..=28_u32 {
                let q = (&self.num * &pow10[s as usize]) / &self.den;
                let scale_to_28 = &pow10[(28 - s) as usize];
                let mut push = |m: u128| {
                    let d = Decimal::from_i128_with_scale(i128::try_from(m).expect("i128"), s)
                        .normalize();
                    candidates.insert(RefBigUint::from(m) * scale_to_28, d);
                };
                if q <= max_m_ref {
                    let q_u128 = u128::try_from(&q).expect("u128");
                    push(q_u128);
                    if q_u128 < MAX_M {
                        push(q_u128 + 1);
                    }
                } else {
                    push(MAX_M);
                }
            }
            let target = &self.num * &pow10[28];
            let mut best_dist: Option<RefBigUint> = None;
            let mut winners = Vec::new();
            for (scaled_28, cand) in candidates {
                let cand_scaled = scaled_28 * &self.den;
                let dist = if target >= cand_scaled {
                    &target - &cand_scaled
                } else {
                    &cand_scaled - &target
                };
                match &best_dist {
                    None => {
                        best_dist = Some(dist);
                        winners.clear();
                        winners.push(cand);
                    }
                    Some(best) => match dist.cmp(best) {
                        Ordering::Less => {
                            best_dist = Some(dist);
                            winners.clear();
                            winners.push(cand);
                        }
                        Ordering::Equal => winners.push(cand),
                        Ordering::Greater => {}
                    },
                }
            }
            let max_scale_m = |d: Decimal| -> u128 {
                let mut m = d.mantissa().unsigned_abs();
                if m == 0 {
                    return 0;
                }
                let mut s = d.scale();
                while s < 28 && m <= MAX_M / 10 {
                    m *= 10;
                    s += 1;
                }
                m
            };
            let mag = match winners.as_slice() {
                [only] => *only,
                [lo, hi] => {
                    if max_scale_m(*lo) % 2 == 0 {
                        *lo
                    } else {
                        *hi
                    }
                }
                _ => panic!("expected 1 or 2 winners"),
            };
            if mag.is_zero() {
                Decimal::ZERO
            } else if self.neg {
                let mut neg = mag;
                neg.set_sign_negative(true);
                neg.normalize()
            } else {
                mag
            }
        }
    }

    let mults = ["1", "2.5", "3", "5", "0.01"];
    let qtys = ["1", "2", "3", "7", "0.3", "1.375"];
    let prices = ["97.3", "100", "101.75", "104.2", "110.3333333333"];
    let costs = ["0", "0.10", "0.33", "1.25", "0.07"];
    let risks = ["3", "7", "10", "0.33", "15.75"];

    let mut prng: u64 = 0x0FAC_1E06_2026_1230;
    let mut next_u64 = || -> u64 {
        prng = prng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = prng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };

    for case in 0..150usize {
        let m_str = mults[(next_u64() as usize) % mults.len()];
        let q1 = dec(qtys[(next_u64() as usize) % qtys.len()]);
        let q2 = dec(qtys[(next_u64() as usize) % qtys.len()]);
        let q_rev = (q1 + q2).normalize();
        let p1 = dec(prices[(next_u64() as usize) % prices.len()]);
        let p2 = dec(prices[(next_u64() as usize) % prices.len()]);
        let p3 = dec(prices[(next_u64() as usize) % prices.len()]);
        let c1 = dec(costs[(next_u64() as usize) % costs.len()]);
        let f1 = dec(costs[(next_u64() as usize) % costs.len()]);
        let c2 = dec(costs[(next_u64() as usize) % costs.len()]);
        let f2 = dec(costs[(next_u64() as usize) % costs.len()]);
        let c3 = dec(costs[(next_u64() as usize) % costs.len()]);
        let f3 = dec(costs[(next_u64() as usize) % costs.len()]);
        let r1 = dec(risks[(next_u64() as usize) % risks.len()]);
        let r2 = dec(risks[(next_u64() as usize) % risks.len()]);

        let contracts = [contract("SYN-ORACLE", "SYN-ORACLE", "USD", m_str)];
        let fills = vec![
            Fill {
                fill_id: format!("O-{case}-1"),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: ts("2026-01-05T14:00:00Z"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ORACLE".to_string(),
                side: Side::Buy,
                quantity: q1,
                price: p1,
                commission: Some(c1),
                fee: Some(f1),
            },
            Fill {
                fill_id: format!("O-{case}-2"),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: ts("2026-01-05T14:01:00Z"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ORACLE".to_string(),
                side: Side::Sell,
                quantity: q_rev,
                price: p2,
                commission: Some(c2),
                fee: Some(f2),
            },
            Fill {
                fill_id: format!("O-{case}-3"),
                order_id: None,
                sequence: Some(3),
                timestamp_utc: ts("2026-01-05T14:02:00Z"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ORACLE".to_string(),
                side: Side::Buy,
                quantity: q2,
                price: p3,
                commission: Some(c3),
                fee: Some(f3),
            },
        ];
        let trade_risks = vec![
            TradeRisk {
                trade_id: "DEMO-A:SYN-ORACLE:1".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some(r1),
            },
            TradeRisk {
                trade_id: "DEMO-A:SYN-ORACLE:2".to_string(),
                currency: "USD".to_string(),
                initial_risk: Some(r2),
            },
        ];

        let out = calculate_positions_and_trades_with_risks(&fills, &contracts, &trade_risks)
            .expect("oracle case ok");

        let rm = RefSignedRat::from_dec(dec(m_str));
        let rq1 = RefSignedRat::from_dec(q1);
        let rq2 = RefSignedRat::from_dec(q2);
        let rq_rev = RefSignedRat::from_dec(q_rev);
        let rp1 = RefSignedRat::from_dec(p1);
        let rp2 = RefSignedRat::from_dec(p2);
        let rp3 = RefSignedRat::from_dec(p3);
        let rcost1 = RefSignedRat::from_dec(c1).add(&RefSignedRat::from_dec(f1));
        let rcost2 = RefSignedRat::from_dec(c2).add(&RefSignedRat::from_dec(f2));
        let rcost3 = RefSignedRat::from_dec(c3).add(&RefSignedRat::from_dec(f3));

        let long_gross = rp2.sub(&rp1).mul(&rq1).mul(&rm);
        let long_exit_cost = rcost2.mul(&rq1).div(&rq_rev);
        let long_cost = rcost1.add(&long_exit_cost);
        let long_net = long_gross.sub(&long_cost);
        let long_r = long_net.div(&RefSignedRat::from_dec(r1));

        let short_gross = rp2.sub(&rp3).mul(&rq2).mul(&rm);
        let short_entry_cost = rcost2.mul(&rq2).div(&rq_rev);
        let short_cost = short_entry_cost.add(&rcost3);
        let short_net = short_gross.sub(&short_cost);
        let short_r = short_net.div(&RefSignedRat::from_dec(r2));

        let total_gross = long_gross.add(&short_gross);
        let total_cost = long_cost.add(&short_cost);
        let total_net = long_net.add(&short_net);
        let total_r = long_r.add(&short_r);

        assert_eq!(
            out.trades[0].realized_gross_pnl,
            long_gross.to_nearest_decimal()
        );
        assert_eq!(
            out.trades[0].realized_cost,
            MonetaryAmount::Known(long_cost.to_nearest_decimal())
        );
        assert_eq!(
            out.trades[0].realized_net_pnl,
            MonetaryAmount::Known(long_net.to_nearest_decimal())
        );
        assert_eq!(
            out.trades[0].r_multiple,
            RMultiple::Calculated(long_r.to_nearest_decimal())
        );

        assert_eq!(
            out.trades[1].realized_gross_pnl,
            short_gross.to_nearest_decimal()
        );
        assert_eq!(
            out.trades[1].realized_cost,
            MonetaryAmount::Known(short_cost.to_nearest_decimal())
        );
        assert_eq!(
            out.trades[1].realized_net_pnl,
            MonetaryAmount::Known(short_net.to_nearest_decimal())
        );
        assert_eq!(
            out.trades[1].r_multiple,
            RMultiple::Calculated(short_r.to_nearest_decimal())
        );

        let usd = out.currency_summary("USD").expect("USD");
        assert_eq!(usd.realized_gross_pnl, total_gross.to_nearest_decimal());
        assert_eq!(
            usd.realized_cost,
            MonetaryAmount::Known(total_cost.to_nearest_decimal())
        );
        assert_eq!(
            usd.realized_net_pnl,
            MonetaryAmount::Known(total_net.to_nearest_decimal())
        );
        assert_eq!(
            usd.total_r,
            RMultiple::Calculated(total_r.to_nearest_decimal())
        );
    }
}
