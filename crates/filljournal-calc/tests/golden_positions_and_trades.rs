//! Hand-calculated golden tests for `filljournal-calc`.
//!
//! Every test uses invented synthetic accounts (`DEMO-A`, `DEMO-B`, `PAPER-A`)
//! and fictional contracts (`SYN-IDX`, `SYN-TEC`, `SYN-MET`, `SYN-EQ`,
//! `SYN-FRAC`, `SYN-IDX-202603`, `SYN-IDX-202606`) with explicit hand-computed
//! expectations documented inline.

use std::collections::{BTreeMap, BTreeSet};

use filljournal_calc::{
    calculate_positions_and_trades, parse_exact_input_decimal, parse_fill_price,
    parse_fill_quantity, ContractSpec, Decimal, DecimalParseError, Fill, LedgerError, LegRole,
    PositionKey, PositionSide, Side, TradeStatus, UtcTimestamp, MAX_CONTRACT_MULTIPLIER,
    MAX_FILL_COST, MAX_FILL_PRICE, MAX_FILL_QUANTITY, MAX_INPUT_SCALE, MIN_CONTRACT_MULTIPLIER,
};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal literal")
}

fn ts(value: &str) -> UtcTimestamp {
    UtcTimestamp::parse_rfc3339_utc(value).expect("valid UTC timestamp")
}

fn contract(symbol: &str, instrument: &str, multiplier: &str) -> ContractSpec {
    ContractSpec {
        contract: symbol.to_string(),
        instrument: instrument.to_string(),
        currency: "USD".to_string(),
        multiplier: dec(multiplier),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fill(
    fill_id: &str,
    order_id: Option<&str>,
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
        order_id: order_id.map(str::to_string),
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

#[test]
fn golden_long_with_additions_and_partial_closes() {
    // Hand calculation for DEMO-A on SYN-IDX (contract multiplier = 5):
    //
    // 1. FILL-1001 (14:30:00Z): Buy 2 @ 4200.25
    //    - Opens Long 2 @ avg 4200.25.
    //    - Entry points = 2 * 4200.25 = 8400.50; leg notional = 8400.50 * 5 = 42002.5.
    // 2. FILL-1002 (14:31:00Z): Buy 3 @ 4201.50
    //    - Adds to Long -> open qty = 5.
    //    - Entry points = 8400.50 + (3 * 4201.50) = 8400.50 + 12604.50 = 21005.00.
    //    - Weighted average entry price = 21005.00 / 5 = 4201.
    //    - Leg notional = 12604.50 * 5 = 63022.5.
    // 3. FILL-1003 (14:35:00Z): Sell 2 @ 4205.00 (partial close)
    //    - Matched against running weighted average entry price 4201.
    //    - Remaining open Long = 5 - 2 = 3; open avg stays 4201.
    //    - Intermediate open notional = 3 * 4201 * 5 = 63015.
    //    - Exit points so far = 2 * 4205.00 = 8410; leg notional = 8410 * 5 = 42050.
    // 4. FILL-1004 (14:40:00Z): Sell 3 @ 4209.00 (final close)
    //    - Matched against running weighted average entry price 4201.
    //    - Position returns to flat (0 open positions).
    //    - Total exit points = 8410 + (3 * 4209.00) = 8410 + 12627 = 21037.
    //    - Weighted average exit price = 21037 / 5 = 4207.4.
    //    - Entry notional = 21005 * 5 = 105025; Exit notional = 21037 * 5 = 105185.

    let contracts = [contract("SYN-IDX", "SYN-IDX", "5")];
    let fills = vec![
        make_fill(
            "FILL-1001",
            Some("ORD-1001"),
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4200.25",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-1002",
            Some("ORD-1002"),
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "3",
            "4201.50",
            Some("1.95"),
            Some("0.84"),
        ),
        make_fill(
            "FILL-1003",
            Some("ORD-1003"),
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "2",
            "4205.00",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-1004",
            Some("ORD-1004"),
            None,
            "2026-01-05T14:40:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "3",
            "4209.00",
            Some("1.95"),
            Some("0.84"),
        ),
    ];

    // Check intermediate state right after the partial close (first 3 fills).
    let partial_output =
        calculate_positions_and_trades(&fills[..3], &contracts).expect("partial sequence");
    assert_eq!(partial_output.positions.len(), 1);
    let open_pos = &partial_output.positions[0];
    assert_eq!(open_pos.account_id, "DEMO-A");
    assert_eq!(open_pos.contract, "SYN-IDX");
    assert_eq!(open_pos.side, PositionSide::Long);
    assert_eq!(open_pos.quantity, dec("3"));
    assert_eq!(open_pos.average_entry_price, dec("4201"));
    assert_eq!(open_pos.notional_value, dec("63015"));
    assert_eq!(open_pos.opened_at, ts("2026-01-05T14:30:00Z"));
    assert_eq!(open_pos.last_fill_at, ts("2026-01-05T14:35:00Z"));
    assert!(!open_pos.has_missing_fee);

    assert_eq!(partial_output.trades.len(), 1);
    let open_trade = &partial_output.trades[0];
    assert_eq!(open_trade.status, TradeStatus::Open);
    assert_eq!(open_trade.entry_quantity, dec("5"));
    assert_eq!(open_trade.exit_quantity, dec("2"));
    assert_eq!(open_trade.open_quantity, dec("3"));
    assert_eq!(open_trade.average_entry_price, dec("4201"));
    assert_eq!(open_trade.open_average_entry_price, Some(dec("4201")));
    assert_eq!(open_trade.average_exit_price, Some(dec("4205")));

    // Check final flat state after all 4 fills.
    let output = calculate_positions_and_trades(&fills, &contracts).expect("full sequence");
    assert!(output.positions.is_empty());
    assert_eq!(output.trades.len(), 1);

    let trade = &output.trades[0];
    assert_eq!(trade.trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(trade.side, PositionSide::Long);
    assert_eq!(trade.status, TradeStatus::Closed);
    assert_eq!(trade.opened_at, ts("2026-01-05T14:30:00Z"));
    assert_eq!(trade.closed_at, Some(ts("2026-01-05T14:40:00Z")));
    assert_eq!(trade.entry_quantity, dec("5"));
    assert_eq!(trade.exit_quantity, dec("5"));
    assert_eq!(trade.open_quantity, dec("0"));
    assert_eq!(trade.max_quantity, dec("5"));
    assert_eq!(trade.average_entry_price, dec("4201"));
    assert_eq!(trade.open_average_entry_price, None);
    assert_eq!(trade.average_exit_price, Some(dec("4207.4")));
    assert_eq!(trade.entry_notional, dec("105025"));
    assert_eq!(trade.exit_notional, dec("105185"));
    assert!(!trade.has_missing_fee);

    assert_eq!(trade.legs.len(), 4);
    assert_eq!(trade.legs[0].role, LegRole::Open);
    assert_eq!(trade.legs[0].notional_value, dec("42002.5"));
    assert_eq!(trade.legs[1].role, LegRole::Add);
    assert_eq!(
        trade.legs[1].position_average_entry_price_after,
        Some(dec("4201"))
    );
    assert_eq!(trade.legs[2].role, LegRole::PartialClose);
    assert_eq!(trade.legs[2].matched_entry_price, Some(dec("4201")));
    assert_eq!(trade.legs[2].position_quantity_after, dec("3"));
    assert_eq!(trade.legs[3].role, LegRole::Close);
    assert_eq!(trade.legs[3].matched_entry_price, Some(dec("4201")));
    assert_eq!(trade.legs[3].position_quantity_after, dec("0"));
    assert_eq!(trade.legs[3].position_average_entry_price_after, None);
}

#[test]
fn golden_short_with_addition_and_partial_close_open() {
    // Hand calculation for DEMO-B on SYN-TEC (contract multiplier = 2):
    //
    // 1. FILL-2001 (15:00:00Z): Sell 1 @ 1850.50 -> Short 1 @ 1850.5
    // 2. FILL-2002 (15:02:00Z): Sell 3 @ 1852.50 -> Short 4
    //    - Entry points = 1850.50 + (3 * 1852.50) = 1850.50 + 5557.50 = 7408.00.
    //    - Weighted average entry price = 7408.00 / 4 = 1852.
    //    - Entry notional = 7408 * 2 = 14816.
    // 3. FILL-2003 (15:10:00Z): Buy 1 @ 1846.00 (partial close)
    //    - Matched entry price = 1852.
    //    - Remaining open Short = 3; open avg stays 1852.
    //    - Open position notional = 3 * 1852 * 2 = 11112.
    //    - Exit notional = 1 * 1846 * 2 = 3692; average exit = 1846.

    let contracts = [contract("SYN-TEC", "SYN-TEC", "2")];
    let fills = vec![
        make_fill(
            "FILL-2001",
            Some("ORD-2001"),
            None,
            "2026-01-05T15:00:00Z",
            "DEMO-B",
            "SYN-TEC",
            Side::Sell,
            "1",
            "1850.50",
            Some("0.85"),
            Some("0.32"),
        ),
        make_fill(
            "FILL-2002",
            Some("ORD-2002"),
            None,
            "2026-01-05T15:02:00Z",
            "DEMO-B",
            "SYN-TEC",
            Side::Sell,
            "3",
            "1852.50",
            Some("2.55"),
            Some("0.96"),
        ),
        make_fill(
            "FILL-2003",
            Some("ORD-2003"),
            None,
            "2026-01-05T15:10:00Z",
            "DEMO-B",
            "SYN-TEC",
            Side::Buy,
            "1",
            "1846.00",
            Some("0.85"),
            Some("0.32"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("short sequence");

    assert_eq!(output.positions.len(), 1);
    let pos = &output.positions[0];
    assert_eq!(pos.account_id, "DEMO-B");
    assert_eq!(pos.contract, "SYN-TEC");
    assert_eq!(pos.contract_multiplier, dec("2"));
    assert_eq!(pos.side, PositionSide::Short);
    assert_eq!(pos.quantity, dec("3"));
    assert_eq!(pos.average_entry_price, dec("1852"));
    assert_eq!(pos.notional_value, dec("11112"));

    assert_eq!(output.trades.len(), 1);
    let trade = &output.trades[0];
    assert_eq!(trade.trade_id, "DEMO-B:SYN-TEC:1");
    assert_eq!(trade.side, PositionSide::Short);
    assert_eq!(trade.status, TradeStatus::Open);
    assert_eq!(trade.closed_at, None);
    assert_eq!(trade.entry_quantity, dec("4"));
    assert_eq!(trade.exit_quantity, dec("1"));
    assert_eq!(trade.open_quantity, dec("3"));
    assert_eq!(trade.max_quantity, dec("4"));
    assert_eq!(trade.average_entry_price, dec("1852"));
    assert_eq!(trade.open_average_entry_price, Some(dec("1852")));
    assert_eq!(trade.average_exit_price, Some(dec("1846")));
    assert_eq!(trade.entry_notional, dec("14816"));
    assert_eq!(trade.exit_notional, dec("3692"));
}

#[test]
fn golden_reversal_long_to_short_single_fill() {
    // Hand calculation for DEMO-A on SYN-MET (contract multiplier = 10):
    //
    // 1. FILL-3001 (14:30:00Z): Buy 2 @ 2450.10 -> Long 2 (4900.20 pts)
    // 2. FILL-3002 (14:32:00Z): Buy 2 @ 2451.10 -> Long 4 (4900.20 + 4902.20 = 9802.40 pts)
    //    - Weighted average entry price = 9802.40 / 4 = 2450.6.
    //    - Trade 1 entry notional = 9802.40 * 10 = 98024.
    // 3. FILL-3003 (14:35:00Z): Sell 7 @ 2455.00 (single fill flips Long 4 -> Short 3)
    //    - Closing slice (ReversalClose): qty 4 of fill_quantity 7 @ 2455.00
    //      - Closes Trade 1 (Long): avg_entry = 2450.6, avg_exit = 2455,
    //        exit_notional = 4 * 2455 * 10 = 98200.
    //    - Opening slice (ReversalOpen): qty 3 of fill_quantity 7 @ 2455.00
    //      - Opens Trade 2 (Short): avg_entry = 2455,
    //        entry_notional = 3 * 2455 * 10 = 73650.
    // 4. FILL-3004 (14:40:00Z): Buy 1 @ 2448.00 (partial close on Short 3)
    //    - Leaves Short 2 @ 2455; open position notional = 2 * 2455 * 10 = 49100.
    //    - Trade 2 exit_notional = 1 * 2448 * 10 = 24480; average_exit_price = 2448.

    let contracts = [contract("SYN-MET", "SYN-MET", "10")];
    let fills = vec![
        make_fill(
            "FILL-3001",
            Some("ORD-3001"),
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Buy,
            "2",
            "2450.10",
            Some("1.50"),
            Some("0.70"),
        ),
        make_fill(
            "FILL-3002",
            Some("ORD-3002"),
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Buy,
            "2",
            "2451.10",
            Some("1.50"),
            Some("0.70"),
        ),
        make_fill(
            "FILL-3003",
            Some("ORD-3003"),
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Sell,
            "7",
            "2455.00",
            Some("5.25"),
            Some("2.45"),
        ),
        make_fill(
            "FILL-3004",
            Some("ORD-3004"),
            None,
            "2026-01-05T14:40:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Buy,
            "1",
            "2448.00",
            Some("0.75"),
            Some("0.35"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("long->short reversal");

    assert_eq!(output.positions.len(), 1);
    let pos = &output.positions[0];
    assert_eq!(pos.trade_id, "DEMO-A:SYN-MET:2");
    assert_eq!(pos.side, PositionSide::Short);
    assert_eq!(pos.quantity, dec("2"));
    assert_eq!(pos.average_entry_price, dec("2455"));
    assert_eq!(pos.notional_value, dec("49100"));
    assert_eq!(pos.opened_at, ts("2026-01-05T14:35:00Z"));

    assert_eq!(output.trades.len(), 2);

    let t1 = &output.trades[0];
    assert_eq!(t1.trade_id, "DEMO-A:SYN-MET:1");
    assert_eq!(t1.side, PositionSide::Long);
    assert_eq!(t1.status, TradeStatus::Closed);
    assert_eq!(t1.entry_quantity, dec("4"));
    assert_eq!(t1.exit_quantity, dec("4"));
    assert_eq!(t1.average_entry_price, dec("2450.6"));
    assert_eq!(t1.average_exit_price, Some(dec("2455")));
    assert_eq!(t1.entry_notional, dec("98024"));
    assert_eq!(t1.exit_notional, dec("98200"));
    assert_eq!(t1.legs[2].role, LegRole::ReversalClose);
    assert_eq!(t1.legs[2].fill_id, "FILL-3003");
    assert_eq!(t1.legs[2].quantity, dec("4"));
    assert_eq!(t1.legs[2].fill_quantity, dec("7"));
    assert_eq!(t1.legs[2].matched_entry_price, Some(dec("2450.6")));

    let t2 = &output.trades[1];
    assert_eq!(t2.trade_id, "DEMO-A:SYN-MET:2");
    assert_eq!(t2.side, PositionSide::Short);
    assert_eq!(t2.status, TradeStatus::Open);
    assert_eq!(t2.entry_quantity, dec("3"));
    assert_eq!(t2.exit_quantity, dec("1"));
    assert_eq!(t2.open_quantity, dec("2"));
    assert_eq!(t2.average_entry_price, dec("2455"));
    assert_eq!(t2.average_exit_price, Some(dec("2448")));
    assert_eq!(t2.entry_notional, dec("73650"));
    assert_eq!(t2.exit_notional, dec("24480"));
    assert_eq!(t2.legs[0].role, LegRole::ReversalOpen);
    assert_eq!(t2.legs[0].fill_id, "FILL-3003");
    assert_eq!(t2.legs[0].quantity, dec("3"));
    assert_eq!(t2.legs[0].fill_quantity, dec("7"));
}

#[test]
fn golden_reversal_short_to_long_single_fill() {
    // Hand calculation for PAPER-A on SYN-IDX (contract multiplier = 5):
    //
    // 1. FILL-4001 (16:00:00Z): Sell 3 @ 4210.00
    //    - Opens Short 3 @ 4210; entry_notional = 3 * 4210 * 5 = 63150.
    // 2. FILL-4002 (16:05:00Z): Buy 5 @ 4204.00 (single fill flips Short 3 -> Long 2)
    //    - ReversalClose (qty 3 of 5): closes Short Trade 1 @ 4204;
    //      exit_notional = 3 * 4204 * 5 = 63060.
    //    - ReversalOpen (qty 2 of 5): opens Long Trade 2 @ 4204;
    //      entry_notional = 2 * 4204 * 5 = 42040.
    // 3. FILL-4003 (16:12:00Z): Sell 2 @ 4212.50
    //    - Closes Long Trade 2 @ 4212.50;
    //      exit_notional = 2 * 4212.5 * 5 = 42125.
    //    - Final state: 0 open positions, 2 closed trades.

    let contracts = [contract("SYN-IDX", "SYN-IDX", "5")];
    let fills = vec![
        make_fill(
            "FILL-4001",
            Some("ORD-4001"),
            None,
            "2026-01-05T16:00:00Z",
            "PAPER-A",
            "SYN-IDX",
            Side::Sell,
            "3",
            "4210.00",
            Some("1.95"),
            Some("0.84"),
        ),
        make_fill(
            "FILL-4002",
            Some("ORD-4002"),
            None,
            "2026-01-05T16:05:00Z",
            "PAPER-A",
            "SYN-IDX",
            Side::Buy,
            "5",
            "4204.00",
            Some("3.25"),
            Some("1.40"),
        ),
        make_fill(
            "FILL-4003",
            Some("ORD-4003"),
            None,
            "2026-01-05T16:12:00Z",
            "PAPER-A",
            "SYN-IDX",
            Side::Sell,
            "2",
            "4212.50",
            Some("1.30"),
            Some("0.56"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("short->long reversal");

    assert!(output.positions.is_empty());
    assert_eq!(output.closed_trades().count(), 2);

    let t1 = &output.trades[0];
    assert_eq!(t1.trade_id, "PAPER-A:SYN-IDX:1");
    assert_eq!(t1.side, PositionSide::Short);
    assert_eq!(t1.status, TradeStatus::Closed);
    assert_eq!(t1.entry_quantity, dec("3"));
    assert_eq!(t1.exit_quantity, dec("3"));
    assert_eq!(t1.average_entry_price, dec("4210"));
    assert_eq!(t1.average_exit_price, Some(dec("4204")));
    assert_eq!(t1.entry_notional, dec("63150"));
    assert_eq!(t1.exit_notional, dec("63060"));
    assert_eq!(t1.legs[1].role, LegRole::ReversalClose);
    assert_eq!(t1.legs[1].quantity, dec("3"));
    assert_eq!(t1.legs[1].fill_quantity, dec("5"));

    let t2 = &output.trades[1];
    assert_eq!(t2.trade_id, "PAPER-A:SYN-IDX:2");
    assert_eq!(t2.side, PositionSide::Long);
    assert_eq!(t2.status, TradeStatus::Closed);
    assert_eq!(t2.entry_quantity, dec("2"));
    assert_eq!(t2.exit_quantity, dec("2"));
    assert_eq!(t2.average_entry_price, dec("4204"));
    assert_eq!(t2.average_exit_price, Some(dec("4212.5")));
    assert_eq!(t2.entry_notional, dec("42040"));
    assert_eq!(t2.exit_notional, dec("42125"));
    assert_eq!(t2.legs[0].role, LegRole::ReversalOpen);
    assert_eq!(t2.legs[0].quantity, dec("2"));
    assert_eq!(t2.legs[0].fill_quantity, dec("5"));
}

#[test]
fn golden_partial_close_then_scale_in_weighted_average() {
    // Hand calculation for DEMO-A on SYN-EQ (contract multiplier = 1):
    //
    // Demonstrates weighted average price when scaling out and then adding back:
    // 1. FILL-5001 (14:30:00Z): Buy 2 @ 100 -> Open Long 2 @ avg 100.
    // 2. FILL-5002 (14:35:00Z): Sell 1 @ 110 -> PartialClose 1 (matched_entry = 100),
    //    remaining Open Long 1 @ avg 100 (basis carried = 1 * 100 = 100).
    // 3. FILL-5003 (14:40:00Z): Buy 1 @ 120 -> Add 1
    //    - Running open position now has 1 @ 100 + 1 @ 120 = 2 units @ avg (100 + 120)/2 = 110!
    //    - Open Position: qty 2, average_entry_price = 110, notional_value = 220.
    //    - Trade-wide entry sum across all 3 bought shares: (2 * 100 + 1 * 120) = 320,
    //      so Trade.average_entry_price = 320 / 3 while Trade.open_average_entry_price = Some(110).
    // 4. FILL-5004 (14:45:00Z): Sell 2 @ 130 -> Close 2 (matched_entry = 110), flat!
    //    - Total entry qty = 3, entry notional = 320, average_entry_price = 320 / 3.
    //    - Total exit qty = 3, exit notional = 110 + 260 = 370, average_exit_price = 370 / 3.
    //    - Peak simultaneous open size max_quantity = 2 (never 3).

    let contracts = [contract("SYN-EQ", "SYN-EQ", "1")];
    let fills = vec![
        make_fill(
            "FILL-5001",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Buy,
            "2",
            "100",
            Some("0.10"),
            Some("0.04"),
        ),
        make_fill(
            "FILL-5002",
            None,
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Sell,
            "1",
            "110",
            Some("0.05"),
            Some("0.02"),
        ),
        make_fill(
            "FILL-5003",
            None,
            None,
            "2026-01-05T14:40:00Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Buy,
            "1",
            "120",
            Some("0.05"),
            Some("0.02"),
        ),
        make_fill(
            "FILL-5004",
            None,
            None,
            "2026-01-05T14:45:00Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Sell,
            "2",
            "130",
            Some("0.10"),
            Some("0.04"),
        ),
    ];

    let expected_entry_avg = (dec("320") / dec("3")).normalize();
    let expected_exit_avg = (dec("370") / dec("3")).normalize();

    // Intermediate state after scale-out + scale-in (first 3 fills):
    let open_out = calculate_positions_and_trades(&fills[..3], &contracts).expect("open snapshot");
    assert_eq!(open_out.positions.len(), 1);
    assert_eq!(open_out.positions[0].quantity, dec("2"));
    assert_eq!(open_out.positions[0].average_entry_price, dec("110"));
    assert_eq!(open_out.positions[0].notional_value, dec("220"));
    assert_eq!(
        open_out.trades[0].open_average_entry_price,
        Some(dec("110"))
    );
    assert_eq!(open_out.trades[0].average_entry_price, expected_entry_avg);

    // Final closed state (all 4 fills):
    let closed_out = calculate_positions_and_trades(&fills, &contracts).expect("closed snapshot");
    assert!(closed_out.positions.is_empty());
    let trade = &closed_out.trades[0];
    assert_eq!(trade.status, TradeStatus::Closed);
    assert_eq!(trade.entry_quantity, dec("3"));
    assert_eq!(trade.exit_quantity, dec("3"));
    assert_eq!(trade.max_quantity, dec("2"));
    assert_eq!(trade.entry_notional, dec("320"));
    assert_eq!(trade.exit_notional, dec("370"));
    assert_eq!(trade.average_entry_price, expected_entry_avg);
    assert_eq!(trade.average_exit_price, Some(expected_exit_avg));
    assert_eq!(trade.open_average_entry_price, None);
    assert_eq!(trade.legs[1].matched_entry_price, Some(dec("100")));
    assert_eq!(trade.legs[3].matched_entry_price, Some(dec("110")));
}

#[test]
fn golden_fractional_decimal_prices_and_quantities_no_float_drift() {
    // Hand calculation for DEMO-A on SYN-FRAC (contract multiplier = 10):
    //
    // Uses 0.1 + 0.2 quantities that incur binary float drift in f64:
    // 1. FILL-6001: Buy 0.1 @ 10.10 -> 1.01 pts (notional 10.1)
    // 2. FILL-6002: Buy 0.2 @ 10.40 -> 2.08 pts (notional 20.8)
    //    - Exact open qty = 0.1 + 0.2 = 0.3 (exact base-10 decimal).
    //    - Total entry pts = 1.01 + 2.08 = 3.09.
    //    - Exact weighted average entry price = 3.09 / 0.3 = 10.3.
    //    - Exact entry notional = 3.09 * 10 = 30.9.
    // 3. FILL-6003: Sell 0.1 @ 10.80 -> PartialClose (1.08 pts, notional 10.8)
    //    - Remaining qty = 0.3 - 0.1 = 0.2, avg stays exactly 10.3.
    // 4. FILL-6004: Sell 0.2 @ 11.10 -> Close (2.22 pts, notional 22.2)
    //    - Total exit pts = 1.08 + 2.22 = 3.30.
    //    - Exact weighted average exit price = 3.30 / 0.3 = 11.
    //    - Exact exit notional = 3.30 * 10 = 33.

    let contracts = [contract("SYN-FRAC", "SYN-FRAC", "10")];
    let fills = vec![
        make_fill(
            "FILL-6001",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-FRAC",
            Side::Buy,
            "0.1",
            "10.10",
            Some("0.05"),
            Some("0.02"),
        ),
        make_fill(
            "FILL-6002",
            None,
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-FRAC",
            Side::Buy,
            "0.2",
            "10.40",
            Some("0.10"),
            Some("0.04"),
        ),
        make_fill(
            "FILL-6003",
            None,
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-FRAC",
            Side::Sell,
            "0.1",
            "10.80",
            Some("0.05"),
            Some("0.02"),
        ),
        make_fill(
            "FILL-6004",
            None,
            None,
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-FRAC",
            Side::Sell,
            "0.2",
            "11.10",
            Some("0.10"),
            Some("0.04"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("fractional decimals");
    assert!(output.positions.is_empty());
    assert_eq!(output.trades.len(), 1);

    let trade = &output.trades[0];
    assert_eq!(trade.entry_quantity.to_string(), "0.3");
    assert_eq!(trade.exit_quantity.to_string(), "0.3");
    assert_eq!(trade.average_entry_price.to_string(), "10.3");
    assert_eq!(trade.average_exit_price.expect("closed").to_string(), "11");
    assert_eq!(trade.entry_notional.to_string(), "30.9");
    assert_eq!(trade.exit_notional.to_string(), "33");
    assert_eq!(trade.legs[2].position_quantity_after.to_string(), "0.2");
    assert_eq!(
        trade.legs[2]
            .matched_entry_price
            .expect("matched")
            .to_string(),
        "10.3"
    );
}

#[test]
fn golden_same_timestamp_tie_breaking_order() {
    // Hand calculation verifying the explicit same-timestamp tie-breaking rules:
    // Order within (account_id, contract) is:
    //   1) timestamp_utc ascending
    //   2) sequence ascending with Some(n) before None
    //   3) fill_id ascending (UTF-8 lexicographical order)
    //
    // All three fills occur at the exact same UTC instant 2026-01-05T14:30:00.5Z:
    // - FILL-Z (sequence = Some(1)): Buy 2 @ 100  -> runs 1st (sequence 1 < sequence 2, despite "Z" > "A")
    // - FILL-A (sequence = Some(2)): Sell 3 @ 105 -> runs 2nd (reverses Long 2 -> Short 1 @ 105)
    // - FILL-0 (sequence = None):    Buy 1 @ 102  -> runs 3rd (None sorts after Some(2), closes Short 1 @ 102)
    //
    // Expected result regardless of input order:
    // - 0 open positions
    // - Trade 1 (Closed Long):  qty 2, avg_entry = 100, avg_exit = 105
    // - Trade 2 (Closed Short): qty 1, avg_entry = 105, avg_exit = 102
    //
    // Also verifies fill_id tie-breaking when both fills share the same timestamp
    // and both have sequence = None:
    // - FILL-0001 (sequence = None): Buy 2 @ 200 -> runs 1st
    // - FILL-0002 (sequence = None): Sell 5 @ 210 -> runs 2nd (flips Long 2 -> Short 3 @ 210)

    let contracts = [contract("SYN-EQ", "SYN-EQ", "1")];

    let sequenced_reversed_input = vec![
        make_fill(
            "FILL-0",
            None,
            None,
            "2026-01-05T14:30:00.5Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Buy,
            "1",
            "102",
            Some("0.05"),
            Some("0.02"),
        ),
        make_fill(
            "FILL-A",
            None,
            Some(2),
            "2026-01-05T14:30:00.5Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Sell,
            "3",
            "105",
            Some("0.15"),
            Some("0.06"),
        ),
        make_fill(
            "FILL-Z",
            None,
            Some(1),
            "2026-01-05T14:30:00.5Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Buy,
            "2",
            "100",
            Some("0.10"),
            Some("0.04"),
        ),
    ];

    let out_seq =
        calculate_positions_and_trades(&sequenced_reversed_input, &contracts).expect("sequenced");
    assert!(out_seq.positions.is_empty());
    assert_eq!(out_seq.trades.len(), 2);

    assert_eq!(out_seq.trades[0].side, PositionSide::Long);
    assert_eq!(out_seq.trades[0].status, TradeStatus::Closed);
    assert_eq!(out_seq.trades[0].entry_quantity, dec("2"));
    assert_eq!(out_seq.trades[0].average_entry_price, dec("100"));
    assert_eq!(out_seq.trades[0].average_exit_price, Some(dec("105")));

    assert_eq!(out_seq.trades[1].side, PositionSide::Short);
    assert_eq!(out_seq.trades[1].status, TradeStatus::Closed);
    assert_eq!(out_seq.trades[1].entry_quantity, dec("1"));
    assert_eq!(out_seq.trades[1].average_entry_price, dec("105"));
    assert_eq!(out_seq.trades[1].average_exit_price, Some(dec("102")));

    // Tie-break by fill_id when sequence is None on both fills.
    let unsequenced_reversed = vec![
        make_fill(
            "FILL-0002",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-B",
            "SYN-EQ",
            Side::Sell,
            "5",
            "210",
            Some("0.25"),
            Some("0.10"),
        ),
        make_fill(
            "FILL-0001",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-B",
            "SYN-EQ",
            Side::Buy,
            "2",
            "200",
            Some("0.10"),
            Some("0.04"),
        ),
    ];

    let out_id =
        calculate_positions_and_trades(&unsequenced_reversed, &contracts).expect("fill_id tie");
    assert_eq!(out_id.positions.len(), 1);
    assert_eq!(out_id.positions[0].side, PositionSide::Short);
    assert_eq!(out_id.positions[0].quantity, dec("3"));
    assert_eq!(out_id.positions[0].average_entry_price, dec("210"));
    assert_eq!(out_id.trades.len(), 2);
    assert_eq!(out_id.trades[0].side, PositionSide::Long);
    assert_eq!(out_id.trades[0].status, TradeStatus::Closed);
    assert_eq!(out_id.trades[0].average_entry_price, dec("200"));
    assert_eq!(out_id.trades[0].average_exit_price, Some(dec("210")));
    assert_eq!(out_id.trades[1].side, PositionSide::Short);
    assert_eq!(out_id.trades[1].status, TradeStatus::Open);
    assert_eq!(out_id.trades[1].open_quantity, dec("3"));
}

#[test]
fn golden_two_accounts_same_instrument_stay_separate() {
    // Account-separation golden test (no copy-trading merge):
    //
    // DEMO-A and DEMO-B both trade the exact same contract SYN-IDX (multiplier = 5)
    // at interleaved UTC timestamps. Opposite-direction fills on DEMO-B must never
    // net against DEMO-A, and same-direction fills must never blend average prices.
    //
    // Interleaved timeline:
    // 1. 14:30:00Z DEMO-A: Buy  2 @ 4200.00 -> DEMO-A Long 2 @ 4200
    // 2. 14:30:30Z DEMO-B: Sell 2 @ 4202.00 -> DEMO-B Short 2 @ 4202 (independent!)
    // 3. 14:31:00Z DEMO-A: Buy  2 @ 4204.00 -> DEMO-A Long 4 @ (8400 + 8408)/4 = 4202
    // 4. 14:32:00Z DEMO-B: Buy  1 @ 4198.00 -> DEMO-B PartialClose 1 -> Short 1 @ 4202
    // 5. 14:33:00Z DEMO-A: Sell 4 @ 4210.00 -> DEMO-A Closed Long 4 (4202 -> 4210), now Flat!
    //
    // Expected:
    // - Open positions: ONLY DEMO-B (Short 1 @ 4202, notional = 1 * 4202 * 5 = 21010).
    // - DEMO-A has 0 open positions and 1 Closed Long trade:
    //   qty 4, avg_entry = 4202, avg_exit = 4210, entry_notional = 84040, exit_notional = 84200.
    // - DEMO-B has 1 Open Short trade:
    //   entry_qty = 2, exit_qty = 1, open_qty = 1, avg_entry = 4202, avg_exit = 4198,
    //   entry_notional = 42020, exit_notional = 20990.

    let contracts = [contract("SYN-IDX", "SYN-IDX", "5")];
    let fills = vec![
        make_fill(
            "FILL-A1",
            Some("ORD-A1"),
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4200.00",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-B1",
            Some("ORD-B1"),
            None,
            "2026-01-05T14:30:30Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Sell,
            "2",
            "4202.00",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-A2",
            Some("ORD-A2"),
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4204.00",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-B2",
            Some("ORD-B2"),
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Buy,
            "1",
            "4198.00",
            Some("0.65"),
            Some("0.28"),
        ),
        make_fill(
            "FILL-A3",
            Some("ORD-A3"),
            None,
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "4",
            "4210.00",
            Some("2.60"),
            Some("1.12"),
        ),
    ];

    let output =
        calculate_positions_and_trades(&fills, &contracts).expect("separate accounts succeed");

    assert_eq!(output.positions.len(), 1);
    assert!(output.position("DEMO-A", "SYN-IDX").is_none());

    let pos_b = output
        .position("DEMO-B", "SYN-IDX")
        .expect("DEMO-B remains open");
    assert_eq!(pos_b.side, PositionSide::Short);
    assert_eq!(pos_b.quantity, dec("1"));
    assert_eq!(pos_b.average_entry_price, dec("4202"));
    assert_eq!(pos_b.notional_value, dec("21010"));

    let trades_a: Vec<_> = output.trades_for("DEMO-A", "SYN-IDX").collect();
    assert_eq!(trades_a.len(), 1);
    assert_eq!(trades_a[0].trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(trades_a[0].side, PositionSide::Long);
    assert_eq!(trades_a[0].status, TradeStatus::Closed);
    assert_eq!(trades_a[0].entry_quantity, dec("4"));
    assert_eq!(trades_a[0].exit_quantity, dec("4"));
    assert_eq!(trades_a[0].average_entry_price, dec("4202"));
    assert_eq!(trades_a[0].average_exit_price, Some(dec("4210")));
    assert_eq!(trades_a[0].entry_notional, dec("84040"));
    assert_eq!(trades_a[0].exit_notional, dec("84200"));

    let trades_b: Vec<_> = output.trades_for("DEMO-B", "SYN-IDX").collect();
    assert_eq!(trades_b.len(), 1);
    assert_eq!(trades_b[0].trade_id, "DEMO-B:SYN-IDX:1");
    assert_eq!(trades_b[0].side, PositionSide::Short);
    assert_eq!(trades_b[0].status, TradeStatus::Open);
    assert_eq!(trades_b[0].entry_quantity, dec("2"));
    assert_eq!(trades_b[0].exit_quantity, dec("1"));
    assert_eq!(trades_b[0].open_quantity, dec("1"));
    assert_eq!(trades_b[0].average_entry_price, dec("4202"));
    assert_eq!(trades_b[0].average_exit_price, Some(dec("4198")));
    assert_eq!(trades_b[0].entry_notional, dec("42020"));
    assert_eq!(trades_b[0].exit_notional, dec("20990"));
}

#[test]
fn golden_multiple_instruments_and_contracts_with_multipliers() {
    // Hand calculation for DEMO-A across multiple instruments and two expiries
    // of the same root instrument SYN-IDX:
    //
    // - SYN-IDX-202603 (instrument SYN-IDX, multiplier 5):
    //   Buy 2 @ 4200 -> Open Long 2, notional = 2 * 4200 * 5 = 42000.
    // - SYN-IDX-202606 (instrument SYN-IDX, multiplier 5):
    //   Sell 2 @ 4220 -> Open Short 2, notional = 2 * 4220 * 5 = 42200.
    //   (Distinct contracts of the same instrument must NOT offset each other.)
    // - SYN-MET (instrument SYN-MET, multiplier 10):
    //   Buy 1 @ 2450, Sell 1 @ 2460 -> Closed Long 1,
    //   entry_notional = 24500, exit_notional = 24600.
    // - SYN-EQ (instrument SYN-EQ, multiplier 1):
    //   Buy 10 @ 128.50 -> Open Long 10, notional = 10 * 128.50 * 1 = 1285.

    let contracts = [
        contract("SYN-IDX-202603", "SYN-IDX", "5"),
        contract("SYN-IDX-202606", "SYN-IDX", "5"),
        contract("SYN-MET", "SYN-MET", "10"),
        contract("SYN-EQ", "SYN-EQ", "1"),
    ];
    let fills = vec![
        make_fill(
            "FILL-M1",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX-202603",
            Side::Buy,
            "2",
            "4200",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-M2",
            None,
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-IDX-202606",
            Side::Sell,
            "2",
            "4220",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-M3",
            None,
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Buy,
            "1",
            "2450",
            Some("0.75"),
            Some("0.35"),
        ),
        make_fill(
            "FILL-M4",
            None,
            None,
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-EQ",
            Side::Buy,
            "10",
            "128.50",
            Some("0.50"),
            Some("0.20"),
        ),
        make_fill(
            "FILL-M5",
            None,
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Sell,
            "1",
            "2460",
            Some("0.75"),
            Some("0.35"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("multi-instrument");

    // Open positions are sorted by (account_id, contract):
    // SYN-EQ, SYN-IDX-202603, SYN-IDX-202606.
    assert_eq!(output.positions.len(), 3);
    assert_eq!(output.positions[0].contract, "SYN-EQ");
    assert_eq!(output.positions[0].contract_multiplier, dec("1"));
    assert_eq!(output.positions[0].notional_value, dec("1285"));

    assert_eq!(output.positions[1].contract, "SYN-IDX-202603");
    assert_eq!(output.positions[1].instrument, "SYN-IDX");
    assert_eq!(output.positions[1].side, PositionSide::Long);
    assert_eq!(output.positions[1].quantity, dec("2"));
    assert_eq!(output.positions[1].notional_value, dec("42000"));

    assert_eq!(output.positions[2].contract, "SYN-IDX-202606");
    assert_eq!(output.positions[2].instrument, "SYN-IDX");
    assert_eq!(output.positions[2].side, PositionSide::Short);
    assert_eq!(output.positions[2].quantity, dec("2"));
    assert_eq!(output.positions[2].notional_value, dec("42200"));

    let met_trades: Vec<_> = output.trades_for("DEMO-A", "SYN-MET").collect();
    assert_eq!(met_trades.len(), 1);
    assert_eq!(met_trades[0].status, TradeStatus::Closed);
    assert_eq!(met_trades[0].contract_multiplier, dec("10"));
    assert_eq!(met_trades[0].entry_notional, dec("24500"));
    assert_eq!(met_trades[0].exit_notional, dec("24600"));
}

#[test]
fn golden_input_order_invariance_across_permutations() {
    // Hand-calculated multi-account, multi-contract dataset including additions,
    // partial closes, reversals, missing fees, and same-timestamp fills:
    //
    // - DEMO-A / SYN-IDX (multiplier 5):
    //   - F-01 (14:30:00Z, seq 1): Buy 2 @ 4200, fee 0.56
    //   - F-02 (14:30:00Z, seq 2): Buy 2 @ 4204, fee None
    //     -> Long 4 @ (8400 + 8408)/4 = 4202, entry_notional = 84040
    //   - F-04 (14:32:00Z): Sell 6 @ 4208, fee 1.68 (reversal)
    //     -> Closes DEMO-A:SYN-IDX:1 (Long 4, 4202 -> 4208, exit_notional = 84160, has_missing_fee = true)
    //     -> Opens DEMO-A:SYN-IDX:2 (Short 2 @ 4208, notional = 42080, has_missing_fee = false)
    // - DEMO-A / SYN-MET (multiplier 10):
    //   - F-08 (14:36:00Z): Sell 2 @ 2455, fee None
    //     -> Open Short 2 @ 2455, notional = 49100, has_missing_fee = true
    // - DEMO-B / SYN-IDX (multiplier 5):
    //   - F-03 (14:31:00Z): Sell 3 @ 4205 -> F-07 (14:35:00Z): Buy 3 @ 4201
    //     -> Closed Short 3 (4205 -> 4201, entry_notional = 63075, exit_notional = 63015), Flat!
    // - PAPER-A / SYN-TEC (multiplier 2):
    //   - F-05 (14:33:00Z): Buy 4 @ 1850 -> F-06 (14:34:00Z): Sell 1 @ 1855
    //     -> Open Long 3 @ 1850 (notional = 11100, entry_notional = 14800, exit_notional = 3710)
    //
    // Expected open positions (3, sorted by account_id then contract):
    //   DEMO-A/SYN-IDX (Short 2 @ 4208), DEMO-A/SYN-MET (Short 2 @ 2455), PAPER-A/SYN-TEC (Long 3 @ 1850).
    // Expected trades (5, sorted by opened_at): 2 Closed, 3 Open.
    // Every input permutation must produce structurally identical output.

    let contracts = [
        contract("SYN-IDX", "SYN-IDX", "5"),
        contract("SYN-TEC", "SYN-TEC", "2"),
        contract("SYN-MET", "SYN-MET", "10"),
    ];
    let canonical_fills = vec![
        make_fill(
            "F-01",
            Some("O-1"),
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4200",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "F-02",
            Some("O-2"),
            Some(2),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4204",
            Some("1.30"),
            None,
        ),
        make_fill(
            "F-03",
            Some("O-3"),
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Sell,
            "3",
            "4205",
            Some("1.95"),
            Some("0.84"),
        ),
        make_fill(
            "F-04",
            Some("O-4"),
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "6",
            "4208",
            Some("3.90"),
            Some("1.68"),
        ),
        make_fill(
            "F-05",
            Some("O-5"),
            None,
            "2026-01-05T14:33:00Z",
            "PAPER-A",
            "SYN-TEC",
            Side::Buy,
            "4",
            "1850",
            Some("3.40"),
            Some("1.28"),
        ),
        make_fill(
            "F-06",
            Some("O-6"),
            None,
            "2026-01-05T14:34:00Z",
            "PAPER-A",
            "SYN-TEC",
            Side::Sell,
            "1",
            "1855",
            Some("0.85"),
            Some("0.32"),
        ),
        make_fill(
            "F-07",
            Some("O-7"),
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Buy,
            "3",
            "4201",
            Some("1.95"),
            Some("0.84"),
        ),
        make_fill(
            "F-08",
            Some("O-8"),
            None,
            "2026-01-05T14:36:00Z",
            "DEMO-A",
            "SYN-MET",
            Side::Sell,
            "2",
            "2455",
            Some("1.50"),
            None,
        ),
    ];

    let baseline =
        calculate_positions_and_trades(&canonical_fills, &contracts).expect("baseline calculation");

    // Verify hand-calculated baseline expectations.
    assert_eq!(baseline.positions.len(), 3);
    assert_eq!(baseline.positions[0].account_id, "DEMO-A");
    assert_eq!(baseline.positions[0].contract, "SYN-IDX");
    assert_eq!(baseline.positions[0].side, PositionSide::Short);
    assert_eq!(baseline.positions[0].quantity, dec("2"));
    assert_eq!(baseline.positions[0].average_entry_price, dec("4208"));
    assert_eq!(baseline.positions[0].notional_value, dec("42080"));
    assert!(!baseline.positions[0].has_missing_fee);

    assert_eq!(baseline.positions[1].account_id, "DEMO-A");
    assert_eq!(baseline.positions[1].contract, "SYN-MET");
    assert_eq!(baseline.positions[1].side, PositionSide::Short);
    assert_eq!(baseline.positions[1].quantity, dec("2"));
    assert_eq!(baseline.positions[1].notional_value, dec("49100"));
    assert!(baseline.positions[1].has_missing_fee);

    assert_eq!(baseline.positions[2].account_id, "PAPER-A");
    assert_eq!(baseline.positions[2].contract, "SYN-TEC");
    assert_eq!(baseline.positions[2].side, PositionSide::Long);
    assert_eq!(baseline.positions[2].quantity, dec("3"));
    assert_eq!(baseline.positions[2].notional_value, dec("11100"));

    assert_eq!(baseline.trades.len(), 5);
    assert_eq!(baseline.closed_trades().count(), 2);
    assert_eq!(baseline.open_trades().count(), 3);
    assert_eq!(baseline.trades[0].trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(baseline.trades[0].average_entry_price, dec("4202"));
    assert_eq!(baseline.trades[0].average_exit_price, Some(dec("4208")));
    assert!(baseline.trades[0].has_missing_fee);
    assert_eq!(baseline.trades[1].trade_id, "DEMO-B:SYN-IDX:1");
    assert_eq!(baseline.trades[1].entry_notional, dec("63075"));
    assert_eq!(baseline.trades[1].exit_notional, dec("63015"));

    // 1. Reversed input order.
    let mut reversed = canonical_fills.clone();
    reversed.reverse();
    assert_eq!(
        calculate_positions_and_trades(&reversed, &contracts).expect("reversed"),
        baseline
    );

    // 2. All cyclic rotations of fills and reversed contracts slice.
    let mut reversed_contracts = contracts.clone();
    reversed_contracts.reverse();
    for shift in 1..canonical_fills.len() {
        let mut rotated = canonical_fills.clone();
        rotated.rotate_left(shift);
        assert_eq!(
            calculate_positions_and_trades(&rotated, &reversed_contracts).expect("rotated"),
            baseline
        );
    }

    // 3. 25 deterministic shuffles using a pure local SplitMix64 PRNG.
    let mut prng_state: u64 = 20_260_105;
    for _ in 0..25 {
        let mut shuffled = canonical_fills.clone();
        for i in (1..shuffled.len()).rev() {
            prng_state = prng_state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = prng_state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let next = z ^ (z >> 31);
            let j = (next as usize) % (i + 1);
            shuffled.swap(i, j);
        }
        assert_eq!(
            calculate_positions_and_trades(&shuffled, &contracts).expect("shuffled"),
            baseline
        );
    }
}

#[test]
fn golden_missing_fee_preserved_not_turned_into_zero() {
    // Hand-checked missing-fee preservation across demo-style fills:
    //
    // 1. DEMO-A / SYN-IDX: entry fill has fee = Some(0.56), exit fill has fee = None.
    //    - Exit leg MUST keep fee == None (never coerced to Some(0)).
    //    - Trade has_missing_fee MUST be true.
    // 2. DEMO-B / SYN-IDX: both fills have explicit zero fee = Some(0).
    //    - Legs keep fee == Some(0).
    //    - Trade has_missing_fee MUST be false (explicit zero != missing).
    // 3. PAPER-A / SYN-IDX: entry fill has fee = Some(0.56), reversal fill has fee = None.
    //    - Both the closed trade (ReversalClose) and the newly opened trade & open position
    //      (ReversalOpen) MUST preserve fee == None and set has_missing_fee == true.

    let contracts = [contract("SYN-IDX", "SYN-IDX", "5")];
    let fills = vec![
        // Case 1: DEMO-A with missing exit fee
        make_fill(
            "FILL-MF1",
            Some("ORD-MF1"),
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "4200",
            Some("1.30"),
            Some("0.56"),
        ),
        make_fill(
            "FILL-MF2",
            Some("ORD-MF2"),
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-A",
            "SYN-IDX",
            Side::Sell,
            "2",
            "4205",
            Some("1.30"),
            None,
        ),
        // Case 2: DEMO-B with explicit zero fees
        make_fill(
            "FILL-ZF1",
            Some("ORD-ZF1"),
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Buy,
            "1",
            "4200",
            Some("0.65"),
            Some("0"),
        ),
        make_fill(
            "FILL-ZF2",
            Some("ORD-ZF2"),
            None,
            "2026-01-05T14:35:00Z",
            "DEMO-B",
            "SYN-IDX",
            Side::Sell,
            "1",
            "4202",
            Some("0.65"),
            Some("0"),
        ),
        // Case 3: PAPER-A with missing fee on reversal fill
        make_fill(
            "FILL-RF1",
            Some("ORD-RF1"),
            None,
            "2026-01-05T14:30:00Z",
            "PAPER-A",
            "SYN-IDX",
            Side::Buy,
            "1",
            "4200",
            Some("0.65"),
            Some("0.28"),
        ),
        make_fill(
            "FILL-RF2",
            Some("ORD-RF2"),
            None,
            "2026-01-05T14:35:00Z",
            "PAPER-A",
            "SYN-IDX",
            Side::Sell,
            "3",
            "4204",
            Some("1.95"),
            None,
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("missing fee handling");

    // Case 1 assertions
    let demo_a_trade = output
        .trades_for("DEMO-A", "SYN-IDX")
        .next()
        .expect("DEMO-A trade");
    assert!(demo_a_trade.has_missing_fee);
    assert_eq!(demo_a_trade.legs[0].fee, Some(dec("0.56")));
    assert_eq!(demo_a_trade.legs[1].fee, None);
    assert_ne!(demo_a_trade.legs[1].fee, Some(Decimal::ZERO));

    // Case 2 assertions: explicit zero fee is NOT missing
    let demo_b_trade = output
        .trades_for("DEMO-B", "SYN-IDX")
        .next()
        .expect("DEMO-B trade");
    assert!(!demo_b_trade.has_missing_fee);
    assert_eq!(demo_b_trade.legs[0].fee, Some(Decimal::ZERO));
    assert_eq!(demo_b_trade.legs[1].fee, Some(Decimal::ZERO));

    // Case 3 assertions: missing fee on reversal fill propagates to both trades and open position
    let paper_trades: Vec<_> = output.trades_for("PAPER-A", "SYN-IDX").collect();
    assert_eq!(paper_trades.len(), 2);
    assert!(paper_trades[0].has_missing_fee);
    assert_eq!(paper_trades[0].legs[1].fee, None);
    assert!(paper_trades[1].has_missing_fee);
    assert_eq!(paper_trades[1].legs[0].fee, None);

    let paper_pos = output
        .position("PAPER-A", "SYN-IDX")
        .expect("PAPER-A open short position");
    assert!(paper_pos.has_missing_fee);
}

#[test]
fn golden_repeating_decimal_average_stays_stable_across_partial_closes() {
    // Hand calculation for DEMO-A on SYN-REP (contract multiplier = 3):
    //
    // Exercises repeating decimal 302 / 3 across consecutive partial closes:
    // 1. FILL-R1: Buy 1 @ 100 -> Long 1, basis 100
    // 2. FILL-R2: Buy 2 @ 101 -> Long 3, basis 302, avg = 302 / 3 = 100.66666666666666666666666667
    // 3. FILL-R3: Sell 1 @ 105 -> PartialClose 1, remaining Long 2
    //    - Weighted average stays identically 302 / 3 (no drift).
    //    - Open notional = (302 * 2 * 3) / 3 = 604 (exact integer!).
    // 4. FILL-R4: Sell 1 @ 106 -> PartialClose 1, remaining Long 1
    //    - Weighted average STILL stays identically 302 / 3.
    //    - Open notional = (302 * 1 * 3) / 3 = 302 (exact integer!).
    // 5. FILL-R5: Buy 1 @ 104 -> Add 1 -> Long 2
    //    - Carried cost = 302 / 3; new cost = 302/3 + 104 = 614/3.
    //    - New running weighted average = (614/3) / 2 = 307 / 3 = 102.33333333333333333333333333.

    let contracts = [contract("SYN-REP", "SYN-REP", "3")];
    let fills = vec![
        make_fill(
            "FILL-R1",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Buy,
            "1",
            "100",
            Some("0.50"),
            Some("0.20"),
        ),
        make_fill(
            "FILL-R2",
            None,
            None,
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Buy,
            "2",
            "101",
            Some("1.00"),
            Some("0.40"),
        ),
        make_fill(
            "FILL-R3",
            None,
            None,
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Sell,
            "1",
            "105",
            Some("0.50"),
            Some("0.20"),
        ),
        make_fill(
            "FILL-R4",
            None,
            None,
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Sell,
            "1",
            "106",
            Some("0.50"),
            Some("0.20"),
        ),
        make_fill(
            "FILL-R5",
            None,
            None,
            "2026-01-05T14:34:00Z",
            "DEMO-A",
            "SYN-REP",
            Side::Buy,
            "1",
            "104",
            Some("0.50"),
            Some("0.20"),
        ),
    ];

    let avg_302_over_3 = (dec("302") / dec("3")).normalize();
    let avg_307_over_3 = (dec("307") / dec("3")).normalize();

    let after_first_partial =
        calculate_positions_and_trades(&fills[..3], &contracts).expect("after 1st partial");
    assert_eq!(after_first_partial.positions[0].quantity, dec("2"));
    assert_eq!(
        after_first_partial.positions[0].average_entry_price,
        avg_302_over_3
    );
    assert_eq!(after_first_partial.positions[0].notional_value, dec("604"));

    let after_second_partial =
        calculate_positions_and_trades(&fills[..4], &contracts).expect("after 2nd partial");
    assert_eq!(after_second_partial.positions[0].quantity, dec("1"));
    assert_eq!(
        after_second_partial.positions[0].average_entry_price,
        avg_302_over_3
    );
    assert_eq!(after_second_partial.positions[0].notional_value, dec("302"));

    let after_readd = calculate_positions_and_trades(&fills, &contracts).expect("after re-add");
    assert_eq!(after_readd.positions[0].quantity, dec("2"));
    assert_eq!(after_readd.positions[0].average_entry_price, avg_307_over_3);
    assert_eq!(after_readd.positions[0].notional_value, dec("614"));
}

#[test]
fn golden_repeated_small_partial_close_and_readd_preserves_weighted_average() {
    // Regression golden test for repeated fractional partial closes and re-adds:
    //
    // Part A — 19 synthetic fills on DEMO-A / SYN-FRAC (multiplier = 1), all priced at 100:
    //   1. Buy 0.002 @ 100 -> Open Long 0.002 @ avg 100.
    //   2..19. Repeat 9 times:
    //          - Sell 0.001 @ 100 -> PartialClose 0.001 (matched_entry = 100),
    //            remaining Long 0.001 @ avg 100.
    //          - Buy  0.001 @ 100 -> Add 0.001 @ 100,
    //            open Long 0.002 @ (0.001 * 100 + 0.001 * 100) / 0.002 = 100.
    //
    // Hand-calculated expected values after all 19 fills:
    //   - Every fill is priced at 100, so the running weighted-average entry price
    //     MUST remain identically 100 at every step (no scale-28 denominator truncation).
    //   - Open Position: Long 0.002, average_entry_price = 100, notional_value = 0.002 * 100 * 1 = 0.2.
    //   - Open Trade:
    //     - entry_quantity = 0.002 + 9 * 0.001 = 0.011
    //     - exit_quantity  = 9 * 0.001 = 0.009
    //     - open_quantity  = 0.002, max_quantity = 0.002
    //     - entry_notional = 0.011 * 100 * 1 = 1.1, exit_notional = 0.009 * 100 * 1 = 0.9
    //     - average_entry_price = 100, open_average_entry_price = Some(100),
    //       average_exit_price = Some(100).
    //
    // Part B — 25 fills on DEMO-B / SYN-FRAC (multiplier = 1) with varying prices:
    //   1. Buy 0.002 @ 100 -> Long 0.002 @ avg 100.
    //   2..25. For k = 1..=12:
    //          - Sell 0.001 @ (100 + k) -> remaining Long 0.001 @ avg (100 + k - 1).
    //          - Buy  0.001 @ (101 + k) -> open Long 0.002 @ ((100 + k - 1) + (101 + k)) / 2 = 100 + k.
    //   Expected after 12 cycles:
    //   - Open Position: Long 0.002, average_entry_price = 112, notional_value = 0.002 * 112 * 1 = 0.224.

    let contracts = [contract("SYN-FRAC", "SYN-FRAC", "1")];

    // Part A: 19 fills all at price 100.
    let mut fills_const = Vec::with_capacity(19);
    fills_const.push(make_fill(
        "FILL-C01",
        None,
        Some(1),
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-FRAC",
        Side::Buy,
        "0.002",
        "100",
        Some("0.01"),
        Some("0.01"),
    ));
    let mut seq: u64 = 1;
    for cycle in 1..=9_u64 {
        seq += 1;
        fills_const.push(make_fill(
            &format!("FILL-C{seq:02}"),
            None,
            Some(seq),
            &format!("2026-01-05T14:30:{:02}Z", cycle * 2 - 1),
            "DEMO-A",
            "SYN-FRAC",
            Side::Sell,
            "0.001",
            "100",
            Some("0.01"),
            Some("0.01"),
        ));
        seq += 1;
        fills_const.push(make_fill(
            &format!("FILL-C{seq:02}"),
            None,
            Some(seq),
            &format!("2026-01-05T14:30:{:02}Z", cycle * 2),
            "DEMO-A",
            "SYN-FRAC",
            Side::Buy,
            "0.001",
            "100",
            Some("0.01"),
            Some("0.01"),
        ));
    }
    assert_eq!(fills_const.len(), 19);

    let out_const =
        calculate_positions_and_trades(&fills_const, &contracts).expect("19-fill sequence");
    assert_eq!(out_const.positions.len(), 1);
    let pos_a = &out_const.positions[0];
    assert_eq!(pos_a.side, PositionSide::Long);
    assert_eq!(pos_a.quantity, dec("0.002"));
    assert_eq!(pos_a.average_entry_price, dec("100"));
    assert_eq!(pos_a.notional_value, dec("0.2"));

    assert_eq!(out_const.trades.len(), 1);
    let trade_a = &out_const.trades[0];
    assert_eq!(trade_a.status, TradeStatus::Open);
    assert_eq!(trade_a.entry_quantity, dec("0.011"));
    assert_eq!(trade_a.exit_quantity, dec("0.009"));
    assert_eq!(trade_a.open_quantity, dec("0.002"));
    assert_eq!(trade_a.max_quantity, dec("0.002"));
    assert_eq!(trade_a.average_entry_price, dec("100"));
    assert_eq!(trade_a.open_average_entry_price, Some(dec("100")));
    assert_eq!(trade_a.average_exit_price, Some(dec("100")));
    assert_eq!(trade_a.entry_notional, dec("1.1"));
    assert_eq!(trade_a.exit_notional, dec("0.9"));
    assert_eq!(trade_a.legs.len(), 19);
    for leg in &trade_a.legs {
        assert_eq!(leg.position_average_entry_price_after, Some(dec("100")));
        if leg.role.is_exit() {
            assert_eq!(leg.matched_entry_price, Some(dec("100")));
        }
    }

    // Part B: 12 varying-price cycles (25 fills) exercising non-constant rational updates.
    let mut fills_varying = Vec::with_capacity(25);
    fills_varying.push(make_fill(
        "FILL-V01",
        None,
        Some(1),
        "2026-01-05T15:00:00Z",
        "DEMO-B",
        "SYN-FRAC",
        Side::Buy,
        "0.002",
        "100",
        Some("0.01"),
        Some("0.01"),
    ));
    let mut vseq: u64 = 1;
    for k in 1..=12_u64 {
        vseq += 1;
        fills_varying.push(make_fill(
            &format!("FILL-V{vseq:02}"),
            None,
            Some(vseq),
            &format!("2026-01-05T15:00:{:02}Z", k * 2 - 1),
            "DEMO-B",
            "SYN-FRAC",
            Side::Sell,
            "0.001",
            &(100 + k).to_string(),
            Some("0.01"),
            Some("0.01"),
        ));
        vseq += 1;
        fills_varying.push(make_fill(
            &format!("FILL-V{vseq:02}"),
            None,
            Some(vseq),
            &format!("2026-01-05T15:00:{:02}Z", k * 2),
            "DEMO-B",
            "SYN-FRAC",
            Side::Buy,
            "0.001",
            &(101 + k).to_string(),
            Some("0.01"),
            Some("0.01"),
        ));
    }
    assert_eq!(fills_varying.len(), 25);

    let out_varying = calculate_positions_and_trades(&fills_varying, &contracts)
        .expect("25-fill varying sequence");
    assert_eq!(out_varying.positions.len(), 1);
    assert_eq!(out_varying.positions[0].quantity, dec("0.002"));
    assert_eq!(out_varying.positions[0].average_entry_price, dec("112"));
    assert_eq!(out_varying.positions[0].notional_value, dec("0.224"));
    assert_eq!(
        out_varying.trades[0].open_average_entry_price,
        Some(dec("112"))
    );
}

#[test]
fn golden_trade_ids_are_unambiguous_with_separator_characters() {
    // Regression golden test for collision-free trade IDs across accounts and contracts
    // containing ':' or '%' characters:
    //
    // - Account "A:B" trading contract "C"     -> trade_id "A%3AB:C:1"
    // - Account "A"   trading contract "B:C"   -> trade_id "A:B%3AC:1"
    // - Account "A%3AB" trading contract "C"   -> trade_id "A%253AB:C:1"
    //
    // Without separator escaping, ("A:B", "C") and ("A", "B:C") would collide on "A:B:C:1".
    // All three accounts must stay separate and receive distinct, deterministic trade IDs
    // matching their open positions.

    let contracts = [contract("C", "SYN-C", "1"), contract("B:C", "SYN-BC", "2")];
    let fills = vec![
        make_fill(
            "FILL-SEP-1",
            None,
            None,
            "2026-01-05T14:30:00Z",
            "A:B",
            "C",
            Side::Buy,
            "1",
            "100",
            Some("0.10"),
            Some("0.05"),
        ),
        make_fill(
            "FILL-SEP-2",
            None,
            None,
            "2026-01-05T14:31:00Z",
            "A",
            "B:C",
            Side::Sell,
            "2",
            "200",
            Some("0.20"),
            Some("0.10"),
        ),
        make_fill(
            "FILL-SEP-3",
            None,
            None,
            "2026-01-05T14:32:00Z",
            "A%3AB",
            "C",
            Side::Buy,
            "3",
            "300",
            Some("0.30"),
            Some("0.15"),
        ),
    ];

    let output =
        calculate_positions_and_trades(&fills, &contracts).expect("separator identifiers ok");

    assert_eq!(output.positions.len(), 3);
    assert_eq!(output.trades.len(), 3);

    let pos_ab_c = output.position("A:B", "C").expect("A:B / C open");
    let pos_a_bc = output.position("A", "B:C").expect("A / B:C open");
    let pos_escaped_c = output.position("A%3AB", "C").expect("A%3AB / C open");

    assert_eq!(pos_ab_c.trade_id, "A%3AB:C:1");
    assert_eq!(pos_a_bc.trade_id, "A:B%3AC:1");
    assert_eq!(pos_escaped_c.trade_id, "A%253AB:C:1");

    assert_ne!(pos_ab_c.trade_id, pos_a_bc.trade_id);
    assert_ne!(pos_ab_c.trade_id, pos_escaped_c.trade_id);
    assert_ne!(pos_a_bc.trade_id, pos_escaped_c.trade_id);

    let trade_ab_c = output.trades_for("A:B", "C").next().expect("A:B trade");
    let trade_a_bc = output.trades_for("A", "B:C").next().expect("A trade");
    let trade_escaped_c = output.trades_for("A%3AB", "C").next().expect("A%3AB trade");

    assert_eq!(trade_ab_c.trade_id, "A%3AB:C:1");
    assert_eq!(trade_a_bc.trade_id, "A:B%3AC:1");
    assert_eq!(trade_escaped_c.trade_id, "A%253AB:C:1");
}

#[test]
fn golden_extreme_scale_weighted_average_matches_exact_value() {
    // Regression golden test for wide cross-scale weighted average within documented
    // intake bounds (qty/price <= 1e9, scale <= 10, multiplier = 1):
    //
    // 1. FILL-EX1: Buy 0.0000000001 (1e-10, scale 10) @ 1000000000 (1e9 = MAX_FILL_PRICE)
    //    - Cost points = 1e-10 * 1e9 = 0.1.
    // 2. FILL-EX2: Buy 7 @ 0.0100000001 (scale 10)
    //    - Cost points = 0.0700000007.
    //
    // Exact combined totals:
    // - Total quantity    = 7.0000000001
    // - Total cost points = 0.1700000007
    // - Exact weighted average = 0.1700000007 / 7.0000000001
    //                          = 0.02428571438536734693735189504375...
    //   Rounded to 28 fractional digits (MidpointNearestEven):
    //                          = 0.024285714385367346937351895.
    //
    // Both Position.average_entry_price and Trade.average_entry_price must match
    // this exact value with no cancellation or precision loss.

    let contracts = [contract("SYN-SCALE", "SYN-SCALE", "1")];
    let fills = vec![
        make_fill(
            "FILL-EX1",
            None,
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-SCALE",
            Side::Buy,
            "0.0000000001",
            "1000000000",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-EX2",
            None,
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-SCALE",
            Side::Buy,
            "7",
            "0.0100000001",
            Some("0"),
            Some("0"),
        ),
    ];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("extreme scale ok");

    let expected_avg = dec("0.024285714385367346937351895");
    assert_eq!(output.positions.len(), 1);
    let pos = &output.positions[0];
    assert_eq!(pos.quantity, dec("7.0000000001"));
    assert_eq!(pos.average_entry_price, expected_avg);

    assert_eq!(output.trades.len(), 1);
    let trade = &output.trades[0];
    assert_eq!(trade.average_entry_price, expected_avg);
    assert_eq!(trade.open_average_entry_price, Some(expected_avg));
    assert_eq!(pos.average_entry_price, trade.average_entry_price);
}

#[test]
fn golden_tiny_quantity_and_price_averages_do_not_underflow_to_zero() {
    // Regression golden test at the minimum allowed scale boundary (10 decimal places,
    // multiplier = 1e-6) so raw notional is 1e-10 * 1e-10 * 1e-6 = 1e-26 (within Decimal):
    //
    // 1. FILL-T1: Buy  0.0000000001 @ 0.0000000001
    // 2. FILL-T2: Buy  0.0000000001 @ 0.0000000001
    //    - Open Position: Long 0.0000000002, average_entry_price = 0.0000000001,
    //      notional_value = 0.0000000002 * 0.0000000001 * 0.000001 = 2e-26.
    //    - Open Trade: average_entry_price = 0.0000000001 (must NOT be 0).
    // 3. FILL-T3: Sell 0.0000000001 @ 0.0000000002
    // 4. FILL-T4: Sell 0.0000000001 @ 0.0000000002
    //    - Closed Trade: average_entry_price = 0.0000000001,
    //      average_exit_price = Some(0.0000000002),
    //      entry_notional = 2e-26, exit_notional = 4e-26.

    let contracts = [contract("SYN-MICRO", "SYN-MICRO", "0.000001")];
    let fills = vec![
        make_fill(
            "FILL-T1",
            None,
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000001",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-T2",
            None,
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Buy,
            "0.0000000001",
            "0.0000000001",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-T3",
            None,
            Some(3),
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000001",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-T4",
            None,
            Some(4),
            "2026-01-05T14:33:00Z",
            "DEMO-A",
            "SYN-MICRO",
            Side::Sell,
            "0.0000000001",
            "0.0000000002",
            Some("0"),
            Some("0"),
        ),
    ];

    // Check open state after the two buys.
    let open_out = calculate_positions_and_trades(&fills[..2], &contracts).expect("open buys ok");
    assert_eq!(open_out.positions.len(), 1);
    assert_eq!(open_out.positions[0].quantity, dec("0.0000000002"));
    assert_eq!(
        open_out.positions[0].average_entry_price,
        dec("0.0000000001")
    );
    assert_eq!(
        open_out.positions[0].notional_value,
        dec("0.00000000000000000000000002")
    );
    assert_eq!(open_out.trades[0].average_entry_price, dec("0.0000000001"));
    assert_eq!(
        open_out.trades[0].open_average_entry_price,
        Some(dec("0.0000000001"))
    );

    // Check closed state after the two sells.
    let closed_out = calculate_positions_and_trades(&fills, &contracts).expect("closed sells ok");
    assert!(closed_out.positions.is_empty());
    assert_eq!(closed_out.trades.len(), 1);
    assert_eq!(closed_out.trades[0].status, TradeStatus::Closed);
    assert_eq!(
        closed_out.trades[0].average_entry_price,
        dec("0.0000000001")
    );
    assert_eq!(
        closed_out.trades[0].average_exit_price,
        Some(dec("0.0000000002"))
    );
    assert_eq!(
        closed_out.trades[0].entry_notional,
        dec("0.00000000000000000000000002")
    );
    assert_eq!(
        closed_out.trades[0].exit_notional,
        dec("0.00000000000000000000000004")
    );
}

#[test]
fn golden_overflow_and_out_of_bounds_inputs_are_rejected_never_truncated() {
    // Regression golden test verifying that out-of-bounds and over-scale inputs are
    // rejected immediately at intake or parsing before any rounding or truncation:
    //
    // 1. 1e12 * 1e12 * 5e4 case (previously above Decimal::MAX) is rejected right at
    //    intake because quantity 1e12 > MAX_FILL_QUANTITY (1e9).
    // 2. Decimal::MAX / 0.1 case (79228162514264337593543950335) is rejected at intake
    //    with QuantityOutOfBounds (max = 1e9).
    // 3. Exact string parsing rejects "1000000000000.00000000000000001" before rounding
    //    (scale 17 > MAX_INPUT_SCALE = 10) both via parse helpers and JSON Fill serde.
    // 4. Values within numeric bounds (<= 1e9) but with more than 10 decimal places
    //    ("1.00000000001" and "42.00000000001") are rejected both by exact parsing
    //    and by calculate_positions_and_trades (ScaleOutOfBounds).
    // 5. Out-of-bounds price (> 1e9), multiplier (< 1e-6 or > 1e5), and fee (> 1e12)
    //    are rejected with explicit errors.

    let contracts = [contract("SYN-OVF", "SYN-OVF", "1")];

    // Case 1: 1e12 * 1e12 * 5e4 is rejected right at intake (quantity > 1e9).
    let huge_mult_contracts = [contract("SYN-BIG", "SYN-BIG", "50000")];
    let huge_notional_fills = vec![make_fill(
        "FILL-1E12",
        None,
        Some(1),
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-BIG",
        Side::Buy,
        "1000000000000",
        "1000000000000",
        Some("0"),
        Some("0"),
    )];
    assert_eq!(
        calculate_positions_and_trades(&huge_notional_fills, &huge_mult_contracts),
        Err(LedgerError::QuantityOutOfBounds {
            fill_id: "FILL-1E12".to_string(),
            quantity: dec("1000000000000"),
            max: MAX_FILL_QUANTITY,
        })
    );

    // Case 2: Decimal::MAX + 0.1 - Decimal::MAX sequence is rejected on fill 1.
    let decimal_max_sequence = vec![
        make_fill(
            "FILL-OVF-1",
            None,
            Some(1),
            "2026-01-05T14:30:00Z",
            "DEMO-A",
            "SYN-OVF",
            Side::Buy,
            "79228162514264337593543950335",
            "0.1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-OVF-2",
            None,
            Some(2),
            "2026-01-05T14:31:00Z",
            "DEMO-A",
            "SYN-OVF",
            Side::Buy,
            "0.1",
            "0.1",
            Some("0"),
            Some("0"),
        ),
        make_fill(
            "FILL-OVF-3",
            None,
            Some(3),
            "2026-01-05T14:32:00Z",
            "DEMO-A",
            "SYN-OVF",
            Side::Sell,
            "79228162514264337593543950335",
            "0.1",
            Some("0"),
            Some("0"),
        ),
    ];
    assert_eq!(
        calculate_positions_and_trades(&decimal_max_sequence, &contracts),
        Err(LedgerError::QuantityOutOfBounds {
            fill_id: "FILL-OVF-1".to_string(),
            quantity: Decimal::MAX,
            max: MAX_FILL_QUANTITY,
        })
    );

    // Case 3: Exact string parsing rejects "1000000000000.00000000000000001" before rounding.
    assert!(matches!(
        parse_exact_input_decimal("1000000000000.00000000000000001"),
        Err(DecimalParseError::ScaleExceedsMax {
            scale: 17,
            max_scale: MAX_INPUT_SCALE,
            ..
        })
    ));
    assert!(parse_fill_quantity("1000000000000.00000000000000001").is_err());

    // Case 4: In-bounds numeric value with > 10 decimal places is rejected everywhere.
    assert!(matches!(
        parse_fill_quantity("1.00000000001"),
        Err(DecimalParseError::ScaleExceedsMax {
            scale: 11,
            max_scale: MAX_INPUT_SCALE,
            ..
        })
    ));
    assert!(matches!(
        parse_fill_price("42.00000000001"),
        Err(DecimalParseError::ScaleExceedsMax {
            scale: 11,
            max_scale: MAX_INPUT_SCALE,
            ..
        })
    ));
    let over_scale_fill = vec![make_fill(
        "FILL-SCALE-11",
        None,
        Some(1),
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-OVF",
        Side::Buy,
        "1.00000000001",
        "100",
        Some("0"),
        Some("0"),
    )];
    assert_eq!(
        calculate_positions_and_trades(&over_scale_fill, &contracts),
        Err(LedgerError::ScaleOutOfBounds {
            context: "Fill",
            identifier: "FILL-SCALE-11".to_string(),
            field: "quantity",
            scale: 11,
            max_scale: MAX_INPUT_SCALE,
        })
    );

    // Case 5: Out-of-bounds price, multiplier, and fee.
    let oob_price = vec![make_fill(
        "FILL-OOB-P",
        None,
        None,
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-OVF",
        Side::Buy,
        "1",
        "1000000001",
        Some("0"),
        Some("0"),
    )];
    assert_eq!(
        calculate_positions_and_trades(&oob_price, &contracts),
        Err(LedgerError::PriceOutOfBounds {
            fill_id: "FILL-OOB-P".to_string(),
            price: dec("1000000001"),
            max: MAX_FILL_PRICE,
        })
    );

    assert_eq!(
        calculate_positions_and_trades(&[], &[contract("SYN-LOW", "SYN-LOW", "0.0000001")]),
        Err(LedgerError::MultiplierOutOfBounds {
            contract: "SYN-LOW".to_string(),
            multiplier: dec("0.0000001"),
            min: MIN_CONTRACT_MULTIPLIER,
            max: MAX_CONTRACT_MULTIPLIER,
        })
    );
    assert_eq!(
        calculate_positions_and_trades(&[], &[contract("SYN-HI", "SYN-HI", "100001")]),
        Err(LedgerError::MultiplierOutOfBounds {
            contract: "SYN-HI".to_string(),
            multiplier: dec("100001"),
            min: MIN_CONTRACT_MULTIPLIER,
            max: MAX_CONTRACT_MULTIPLIER,
        })
    );

    let oob_fee = vec![make_fill(
        "FILL-OOB-F",
        None,
        None,
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-OVF",
        Side::Buy,
        "1",
        "100",
        Some("0"),
        Some("1000000000001"),
    )];
    assert_eq!(
        calculate_positions_and_trades(&oob_fee, &contracts),
        Err(LedgerError::FeeOutOfBounds {
            fill_id: "FILL-OOB-F".to_string(),
            fee: dec("1000000000001"),
            max: MAX_FILL_COST,
        })
    );
}

#[test]
fn property_open_quantity_equals_sum_of_buys_minus_sum_of_sells_or_errors() {
    // Deterministic property test over 500 synthetic multi-account, multi-contract
    // fill sequences (longs, shorts, additions, partial closes, reversals, max-scale
    // 10-dp quantities, and occasional out-of-bounds / over-scale inputs):
    //
    // Invariant: for every (account_id, contract) group, either
    // `calculate_positions_and_trades` returns an explicit error, OR the signed
    // open position quantity equals `sum(buy quantities) - sum(sell quantities)`
    // exactly (with flat positions omitted from `output.positions`).

    let contracts = [
        contract("SYN-IDX", "SYN-IDX", "5"),
        contract("SYN-TEC", "SYN-TEC", "2"),
        contract("SYN-FRAC", "SYN-FRAC", "1"),
    ];
    let accounts = ["DEMO-A", "DEMO-B", "PAPER-A"];
    let qty_choices = [
        "1",
        "2",
        "3",
        "5",
        "0.1",
        "0.2",
        "0.001",
        "0.002",
        "0.25",
        "1.375",
        "0.0000000001",
        "1000000000",
        "1.00000000001",
        "1000000001",
        "79228162514264337593543950335",
    ];
    let price_choices = [
        "0.1",
        "10.5",
        "100",
        "1850.25",
        "4201.75",
        "0.0000000001",
        "1000000000",
    ];

    let mut state: u64 = 202_601_050_005;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };

    let mut succeeded = 0usize;
    let mut rejected = 0usize;

    for case in 0..500usize {
        let count = (next_u64() as usize % 24) + 1;
        let pool_len = if case % 5 == 0 {
            qty_choices.len()
        } else {
            qty_choices.len() - 3
        };

        let mut fills = Vec::with_capacity(count);
        for i in 0..count {
            let account = accounts[(next_u64() as usize) % accounts.len()];
            let sym = contracts[(next_u64() as usize) % contracts.len()]
                .contract
                .as_str();
            let side = if (next_u64() & 1) == 0 {
                Side::Buy
            } else {
                Side::Sell
            };
            let qty = qty_choices[(next_u64() as usize) % pool_len];
            let price = price_choices[(next_u64() as usize) % price_choices.len()];
            fills.push(Fill {
                fill_id: format!("P-{case}-{i}"),
                order_id: None,
                sequence: Some(i as u64),
                timestamp_utc: UtcTimestamp::from_unix_secs(1_767_623_400 + (i as i64))
                    .expect("valid timestamp"),
                account_id: account.to_string(),
                contract: sym.to_string(),
                side,
                quantity: dec(qty),
                price: dec(price),
                commission: Some(dec("0.25")),
                fee: if (next_u64() & 3) == 0 {
                    None
                } else {
                    Some(dec("0.10"))
                },
            });
        }

        match calculate_positions_and_trades(&fills, &contracts) {
            Err(_) => {
                rejected += 1;
            }
            Ok(output) => {
                succeeded += 1;
                let mut signed_net: BTreeMap<PositionKey, Decimal> = BTreeMap::new();
                let mut keys = BTreeSet::new();
                for fill in &fills {
                    let key = fill.position_key();
                    keys.insert(key.clone());
                    let delta = match fill.side {
                        Side::Buy => fill.quantity,
                        Side::Sell => -fill.quantity,
                    };
                    let entry = signed_net.entry(key).or_insert(Decimal::ZERO);
                    *entry = entry
                        .checked_add(delta)
                        .expect("net quantity fits exactly when engine returned Ok");
                }

                for key in keys {
                    let net = signed_net[&key].normalize();
                    let pos = output.position(&key.account_id, &key.contract);
                    if net.is_zero() {
                        assert!(
                            pos.is_none(),
                            "case {case}: net 0 for {:?} must produce no open position",
                            key
                        );
                    } else if net.is_sign_positive() {
                        let pos = pos.expect("positive net must produce open Long position");
                        assert_eq!(pos.side, PositionSide::Long);
                        assert_eq!(pos.quantity, net);
                    } else {
                        let pos = pos.expect("negative net must produce open Short position");
                        assert_eq!(pos.side, PositionSide::Short);
                        assert_eq!(pos.quantity, -net);
                    }
                }
            }
        }
    }

    assert!(
        succeeded > 350,
        "expected >350 valid cases, got {succeeded}"
    );
    assert!(rejected > 20, "expected >20 rejected cases, got {rejected}");
}

#[test]
fn golden_mantissa_boundary_notional_rounds_to_nearest_decimal() {
    // Hand-calculated golden regression test (mantissa-boundary rounding case):
    //   Single Buy fill:
    //     quantity   = 28147.4976710656 (= 2^48 / 10^10, within bounds: <= 1e9, scale 10)
    //     price      = 28147.4976710656 (= 2^48 / 10^10, within bounds: <= 1e9, scale 10)
    //     multiplier = 1
    //
    //   Exact mathematical notional:
    //     (2^48 / 10^10) * (2^48 / 10^10) * 1
    //     = 2^96 / 10^20
    //     = 79228162514264337593543950336 / 10^20
    //     = 792281625.14264337593543950336
    //
    //   Adjacent representable 96-bit Decimal values:
    //     L = 792281625.14264337593543950335 = (2^96 - 1) / 10^20  (distance = 1e-20)
    //     R = 792281625.1426433759354395034  = 7922816251426433759354395034 / 10^19 (distance = 4e-20)
    //
    //   Because 1e-20 < 4e-20, the nearest representable Decimal is L:
    //     792281625.14264337593543950335 (not 792281625.1426433759354395034).

    let contracts = [contract("SYN-BOUND", "SYN-BOUND", "1")];
    let fills = [make_fill(
        "F-BOUND-1",
        None,
        Some(1),
        "2026-01-05T14:30:00Z",
        "DEMO-A",
        "SYN-BOUND",
        Side::Buy,
        "28147.4976710656",
        "28147.4976710656",
        None,
        None,
    )];

    let output = calculate_positions_and_trades(&fills, &contracts).expect("calculation succeeds");
    assert_eq!(output.positions.len(), 1);
    assert_eq!(output.trades.len(), 1);

    let expected_notional = dec("792281625.14264337593543950335");
    let pos = &output.positions[0];
    assert_eq!(pos.side, PositionSide::Long);
    assert_eq!(pos.quantity, dec("28147.4976710656"));
    assert_eq!(pos.average_entry_price, dec("28147.4976710656"));
    assert_eq!(pos.notional_value, expected_notional);

    let trade = &output.trades[0];
    assert_eq!(trade.status, TradeStatus::Open);
    assert_eq!(trade.average_entry_price, dec("28147.4976710656"));
    assert_eq!(trade.entry_notional, expected_notional);
    assert_eq!(trade.legs.len(), 1);
    assert_eq!(trade.legs[0].notional_value, expected_notional);
}

#[test]
fn property_engine_averages_and_notionals_match_num_bigint_nearest_decimal() {
    // End-to-end property test comparing `calculate_positions_and_trades`
    // outputs (weighted-average entry price and entry notional across multi-fill
    // long sequences including mantissa-boundary inputs) against an independent
    // `num_bigint::BigUint` nearest-representable-Decimal oracle.

    use num_bigint::BigUint as RefBigUint;
    use std::cmp::Ordering;
    use std::collections::BTreeMap as StdBTreeMap;

    const MAX_M: u128 = 79_228_162_514_264_337_593_543_950_335;

    fn dec_to_ref_rat(d: Decimal) -> (RefBigUint, RefBigUint) {
        let norm = d.normalize();
        let num = RefBigUint::from(norm.mantissa().unsigned_abs());
        let den = RefBigUint::from(10_u32).pow(norm.scale());
        (num, den)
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

    fn ref_nearest_decimal(num: &RefBigUint, den: &RefBigUint) -> Decimal {
        let max_m_ref = RefBigUint::from(MAX_M);
        let ten = RefBigUint::from(10_u32);
        let mut pow10 = Vec::with_capacity(29);
        pow10.push(RefBigUint::from(1_u32));
        for _ in 0..28 {
            pow10.push(pow10.last().expect("non-empty") * &ten);
        }

        let mut candidates: StdBTreeMap<RefBigUint, Decimal> = StdBTreeMap::new();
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
        match winners.as_slice() {
            [only] => *only,
            [lo, hi] => {
                if max_scale_mantissa(*lo) % 2 == 0 {
                    *lo
                } else {
                    *hi
                }
            }
            _ => panic!("expected 1 or 2 winners"),
        }
    }

    let mult_choices = ["1", "0.000001", "2.5", "50", "100000"];
    let qty_choices = [
        "1",
        "3",
        "7",
        "0.3333333333",
        "28147.4976710656",
        "792281625.1426433759",
        "0.0000000001",
        "999999999.9999999999",
    ];
    let price_choices = [
        "1",
        "100.3333333333",
        "28147.4976710656",
        "28147.4976710657",
        "792281625.1426433759",
        "0.0000000001",
        "333333333.3333333333",
    ];

    let mut state: u64 = 0x51A7_E296_2026_1230;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };

    for case in 0..200usize {
        let mult_str = mult_choices[(next_u64() as usize) % mult_choices.len()];
        let mult_dec = dec(mult_str);
        let contracts = [contract("SYN-ROUND", "SYN-ROUND", mult_str)];
        let count = (next_u64() as usize % 6) + 1;

        let mut fills = Vec::with_capacity(count);
        let mut total_qty_num = RefBigUint::from(0_u32);
        let mut total_qty_den = RefBigUint::from(1_u32);
        let mut total_cost_num = RefBigUint::from(0_u32);
        let mut total_cost_den = RefBigUint::from(1_u32);
        let (mult_num, mult_den) = dec_to_ref_rat(mult_dec);

        for i in 0..count {
            let q_str = qty_choices[(next_u64() as usize) % qty_choices.len()];
            let p_str = price_choices[(next_u64() as usize) % price_choices.len()];
            let q_dec = dec(q_str);
            let p_dec = dec(p_str);

            let (qn, qd) = dec_to_ref_rat(q_dec);
            let (pn, pd) = dec_to_ref_rat(p_dec);

            // total_qty += q
            total_qty_num = &total_qty_num * &qd + &qn * &total_qty_den;
            total_qty_den *= &qd;

            // total_cost += q * p
            let leg_cost_num = &qn * &pn;
            let leg_cost_den = &qd * &pd;
            total_cost_num = &total_cost_num * &leg_cost_den + &leg_cost_num * &total_cost_den;
            total_cost_den *= &leg_cost_den;

            fills.push(Fill {
                fill_id: format!("R-{case}-{i}"),
                order_id: None,
                sequence: Some(i as u64),
                timestamp_utc: UtcTimestamp::from_unix_secs(1_767_623_400 + (i as i64))
                    .expect("valid timestamp"),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-ROUND".to_string(),
                side: Side::Buy,
                quantity: q_dec,
                price: p_dec,
                commission: None,
                fee: None,
            });
        }

        let output = calculate_positions_and_trades(&fills, &contracts)
            .expect("all bounded buy fills fit in Decimal");
        assert_eq!(output.positions.len(), 1);
        assert_eq!(output.trades.len(), 1);

        // Exact average entry price = total_cost / total_qty
        let avg_num = &total_cost_num * &total_qty_den;
        let avg_den = &total_cost_den * &total_qty_num;
        let expected_avg = ref_nearest_decimal(&avg_num, &avg_den);

        // Exact entry notional = total_cost * multiplier
        let notional_num = &total_cost_num * &mult_num;
        let notional_den = &total_cost_den * &mult_den;
        let expected_notional = ref_nearest_decimal(&notional_num, &notional_den);

        let pos = &output.positions[0];
        let trade = &output.trades[0];
        assert_eq!(
            pos.average_entry_price, expected_avg,
            "case {case}: position average_entry_price must be nearest representable Decimal"
        );
        assert_eq!(
            trade.average_entry_price, expected_avg,
            "case {case}: trade average_entry_price must be nearest representable Decimal"
        );
        assert_eq!(
            pos.notional_value, expected_notional,
            "case {case}: position notional_value must be nearest representable Decimal"
        );
        assert_eq!(
            trade.entry_notional, expected_notional,
            "case {case}: trade entry_notional must be nearest representable Decimal"
        );
    }
}
