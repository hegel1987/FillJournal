//! Hand-calculated golden tests for Phase 13 trade reports in `filljournal-calc`.
//!
//! All data is synthetic and invented (`LIVE-A`, `LIVE-B`, `OTHER-A`, `SIM-A`,
//! `DEMO-A`, `PAPER-A`, `SYN-IDX`, `SYN-IDX-H6`, `SYN-IDX-M6`, `SYN-MET`,
//! `SYN-EUR`, `SYN-JPY`). Every expected golden number is calculated by hand
//! and verified inline.

use filljournal_calc::{
    calculate_positions_and_trades_with_risks, calculate_trade_report, ContractSpec, Decimal, Fill,
    LedgerError, MonetaryAmount, RMultiple, ReportAccountKind, ReportAccountScope, ReportOptions,
    ReportTag, ReportTradeInput, Side, TradeRisk, TradeStatus, UtcTimestamp, WinRate,
};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal")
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

fn tag(id: i64, name: &str) -> ReportTag {
    ReportTag {
        tag_id: id,
        name: name.to_string(),
    }
}

#[test]
fn golden_empty_dataset_returns_clean_empty_report() {
    let default_report =
        calculate_trade_report(&[], &ReportOptions::default()).expect("empty default report");
    assert!(default_report.separate_simulation_accounts);
    assert!(default_report.is_empty);
    assert_eq!(default_report.total_trade_count, 0);
    assert_eq!(default_report.live_trade_count, 0);
    assert_eq!(default_report.simulation_trade_count, 0);
    assert_eq!(default_report.missing_cost_trade_count, 0);
    assert_eq!(default_report.missing_fee_trade_count, 0);
    assert!(default_report.currencies.is_empty());
    assert!(default_report.sections.is_empty());

    let combined_report = calculate_trade_report(
        &[],
        &ReportOptions {
            separate_simulation_accounts: false,
        },
    )
    .expect("empty combined report");
    assert!(!combined_report.separate_simulation_accounts);
    assert!(combined_report.is_empty);
    assert!(combined_report.sections.is_empty());
}

#[test]
fn golden_end_to_end_summary_groupings_curve_and_permutation_invariance() {
    // Hand-calculated synthetic live dataset (all USD):
    //
    // Contracts:
    //   - SYN-IDX-H6 (instrument = SYN-IDX, USD, mult = 5)
    //   - SYN-IDX-M6 (instrument = SYN-IDX, USD, mult = 5)
    //   - SYN-MET    (instrument = SYN-MET, USD, mult = 10)
    //
    // Trade 1 (LIVE-A:SYN-IDX-H6:1, closed long, realized 2026-01-05T14:40:00Z):
    //   - Buy 2 @ 100 (comm 1.00, fee 0.50) -> Sell 2 @ 110 (comm 1.00, fee 0.50)
    //   - gross = (110 - 100) * 2 * 5 = +100
    //   - comm  = 2, fee = 1, cost = 3, net = +97
    //   - risk  = 48.50 -> R = 97 / 48.5 = +2
    //   - tags  = [1: "Breakout", 2: "Morning"]
    //
    // Trade 2 (LIVE-A:SYN-IDX-M6:1, closed short, realized 2026-01-05T16:00:00Z):
    //   - Sell 1 @ 100 (comm 1.00, fee 0.50) -> Buy 1 @ 108 (comm 1.00, fee 0.50)
    //   - gross = (100 - 108) * 1 * 5 = -40
    //   - comm  = 2, fee = 1, cost = 3, net = -43
    //   - risk  = 43 -> R = -43 / 43 = -1
    //   - tags  = [1: "Breakout"]
    //
    // Trade 3 (LIVE-B:SYN-MET:1, closed breakeven long, realized 2026-01-06T10:15:00Z):
    //   - Buy 1 @ 200 (comm 1.25, fee 0.75) -> Sell 1 @ 200.4 (comm 1.25, fee 0.75)
    //   - gross = (200.4 - 200) * 1 * 10 = +4
    //   - comm  = 2.5, fee = 1.5, cost = 4, net = 0 (breakeven!)
    //   - risk  = 10 -> R = 0 / 10 = 0
    //   - tags  = [3: "Reversal"]
    //
    // Trade 4 (LIVE-B:SYN-MET:2, open long with partial close on 2026-01-07T09:30:00Z):
    //   - Buy 2 @ 200 (comm 2.00, fee 1.00) -> PartialClose Sell 1 @ 205 (comm 1.00, fee 0.50)
    //   - Matched entry cost for 1 of 2 = comm 1.00 + fee 0.50 = 1.50
    //   - Exit cost = comm 1.00 + fee 0.50 = 1.50
    //   - realized_gross = (205 - 200) * 1 * 10 = +50
    //   - realized_comm = 2, realized_fee = 1, realized_cost = 3, realized_net = +47
    //   - open_comm = 1, open_fee = 0.5, open_cost = 1.5
    //   - risk = None -> R = NotCalculable
    //   - tags = [] (Untagged)
    //
    // Trade 5 (LIVE-A:SYN-MET:1, open long with zero exits, opened 2026-01-07T11:00:00Z):
    //   - Buy 1 @ 210 (comm 1.00, fee 0.50)
    //   - realized_gross = 0, realized_cost = 0, realized_net = 0
    //   - open_comm = 1, open_fee = 0.5, open_cost = 1.5
    //   - risk = None -> R = NotCalculable
    //   - tags = [2: "Morning"]
    //
    // Summary Totals (Live / USD):
    //   - trade_count = 5 (closed = 3, open = 2)
    //   - closed outcomes: winning = 1 (T1), losing = 1 (T2), breakeven = 1 (T3), unknown = 0
    //   - win_rate = 1 * 100 / 3 = 33.333333333333333333333333333% (29 digits, scale 27)
    //   - realized_gross_pnl = 100 + (-40) + 4 + 50 + 0 = +114
    //   - realized_commission = 2 + 2 + 2.5 + 2 + 0 = 8.5
    //   - realized_fee = 1 + 1 + 1.5 + 1 + 0 = 4.5
    //   - realized_cost = 3 + 3 + 4 + 3 + 0 = 13
    //   - realized_net_pnl = 97 + (-43) + 0 + 47 + 0 = +101
    //   - open_commission = 0 + 0 + 0 + 1 + 1 = 2
    //   - open_fee = 0 + 0 + 0 + 0.5 + 0.5 = 1
    //   - open_cost = 0 + 0 + 0 + 1.5 + 1.5 = 3
    //   - r_calculated = 3 (T1: 2, T2: -1, T3: 0), r_not_calculable = 2, r_unknown = 0
    //   - total_r = 2 + (-1) + 0 = 1
    //   - average_r = 1 / 3 = 0.3333333333333333333333333333
    //
    // Realized Result Curve (4 trades with exit_quantity > 0: T1, T2, T3, T4):
    //   - Point 1 (T1, 2026-01-05): cum_gross = 100, cum_cost = 3,  cum_net = 97
    //   - Point 2 (T2, 2026-01-05): cum_gross = 60,  cum_cost = 6,  cum_net = 54
    //   - Point 3 (T3, 2026-01-06): cum_gross = 64,  cum_cost = 10, cum_net = 54
    //   - Point 4 (T4, 2026-01-07): cum_gross = 114, cum_cost = 13, cum_net = 101
    //   - min_value = 0, max_value = 114, zero_y_permille = 1000
    //   - x_permille = [250, 500, 750, 1000]
    //   - Point 4 gross_y_permille = 0 (at max 114), net_y_permille = round((114 - 101)*1000 / 114) = round(13000/114) = 114

    let contracts = [
        contract("SYN-IDX-H6", "SYN-IDX", "USD", "5"),
        contract("SYN-IDX-M6", "SYN-IDX", "USD", "5"),
        contract("SYN-MET", "SYN-MET", "USD", "10"),
    ];
    let fills = vec![
        // Trade 1
        make_fill(
            "F1-OPEN",
            Some(1),
            "2026-01-05T14:30:00Z",
            "LIVE-A",
            "SYN-IDX-H6",
            Side::Buy,
            "2",
            "100",
            Some("1.00"),
            Some("0.50"),
        ),
        make_fill(
            "F1-CLOSE",
            Some(2),
            "2026-01-05T14:40:00Z",
            "LIVE-A",
            "SYN-IDX-H6",
            Side::Sell,
            "2",
            "110",
            Some("1.00"),
            Some("0.50"),
        ),
        // Trade 2
        make_fill(
            "F2-OPEN",
            Some(1),
            "2026-01-05T15:30:00Z",
            "LIVE-A",
            "SYN-IDX-M6",
            Side::Sell,
            "1",
            "100",
            Some("1.00"),
            Some("0.50"),
        ),
        make_fill(
            "F2-CLOSE",
            Some(2),
            "2026-01-05T16:00:00Z",
            "LIVE-A",
            "SYN-IDX-M6",
            Side::Buy,
            "1",
            "108",
            Some("1.00"),
            Some("0.50"),
        ),
        // Trade 3
        make_fill(
            "F3-OPEN",
            Some(1),
            "2026-01-06T10:00:00Z",
            "LIVE-B",
            "SYN-MET",
            Side::Buy,
            "1",
            "200",
            Some("1.25"),
            Some("0.75"),
        ),
        make_fill(
            "F3-CLOSE",
            Some(2),
            "2026-01-06T10:15:00Z",
            "LIVE-B",
            "SYN-MET",
            Side::Sell,
            "1",
            "200.4",
            Some("1.25"),
            Some("0.75"),
        ),
        // Trade 4 (open with partial close)
        make_fill(
            "F4-OPEN",
            Some(1),
            "2026-01-07T09:00:00Z",
            "LIVE-B",
            "SYN-MET",
            Side::Buy,
            "2",
            "200",
            Some("2.00"),
            Some("1.00"),
        ),
        make_fill(
            "F4-PARTIAL",
            Some(2),
            "2026-01-07T09:30:00Z",
            "LIVE-B",
            "SYN-MET",
            Side::Sell,
            "1",
            "205",
            Some("1.00"),
            Some("0.50"),
        ),
        // Trade 5 (open without exits)
        make_fill(
            "F5-OPEN",
            Some(1),
            "2026-01-07T11:00:00Z",
            "LIVE-A",
            "SYN-MET",
            Side::Buy,
            "1",
            "210",
            Some("1.00"),
            Some("0.50"),
        ),
    ];
    let risks = vec![
        TradeRisk {
            trade_id: "LIVE-A:SYN-IDX-H6:1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some(dec("48.50")),
        },
        TradeRisk {
            trade_id: "LIVE-A:SYN-IDX-M6:1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some(dec("43")),
        },
        TradeRisk {
            trade_id: "LIVE-B:SYN-MET:1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some(dec("10")),
        },
    ];

    let calc = calculate_positions_and_trades_with_risks(&fills, &contracts, &risks)
        .expect("calculation succeeds");
    assert_eq!(calc.trades.len(), 5);

    let inputs: Vec<ReportTradeInput> = calc
        .trades
        .iter()
        .map(|t| {
            let (display_name, tags) = match t.trade_id.as_str() {
                "LIVE-A:SYN-IDX-H6:1" => (
                    "Live Alpha",
                    vec![tag(1, "Breakout"), tag(2, "Morning"), tag(1, "Breakout")], // intentional dup tag to verify dedup
                ),
                "LIVE-A:SYN-IDX-M6:1" => ("Live Alpha", vec![tag(1, "Breakout")]),
                "LIVE-B:SYN-MET:1" => ("Live Beta", vec![tag(3, "Reversal")]),
                "LIVE-B:SYN-MET:2" => ("Live Beta", vec![]),
                "LIVE-A:SYN-MET:1" => ("Live Alpha", vec![tag(2, "Morning")]),
                other => panic!("unexpected trade_id {other}"),
            };
            ReportTradeInput::from_trade(t, display_name, ReportAccountKind::Live, tags)
        })
        .collect();

    let report =
        calculate_trade_report(&inputs, &ReportOptions::default()).expect("report succeeds");

    // Verify permutation invariance: reversed inputs yield identical output.
    let reversed: Vec<ReportTradeInput> = inputs.iter().rev().cloned().collect();
    let report_rev =
        calculate_trade_report(&reversed, &ReportOptions::default()).expect("reversed report");
    assert_eq!(report, report_rev);

    assert!(!report.is_empty);
    assert!(report.separate_simulation_accounts);
    assert_eq!(report.total_trade_count, 5);
    assert_eq!(report.live_trade_count, 5);
    assert_eq!(report.simulation_trade_count, 0);
    assert_eq!(report.missing_cost_trade_count, 0);
    assert_eq!(report.missing_fee_trade_count, 0);
    assert_eq!(report.currencies, vec!["USD"]);
    assert_eq!(report.sections.len(), 1);

    let live_section = &report.sections[0];
    assert_eq!(live_section.scope, ReportAccountScope::Live);
    assert!(!live_section.is_simulation);
    assert_eq!(live_section.account_ids, vec!["LIVE-A", "LIVE-B"]);
    assert_eq!(live_section.currencies.len(), 1);

    let usd = &live_section.currencies[0];
    assert_eq!(usd.currency, "USD");
    assert!(usd.has_multi_tag_overlap);

    // Summary assertions
    assert_eq!(usd.summary.trade_count, 5);
    assert_eq!(usd.summary.closed_trade_count, 3);
    assert_eq!(usd.summary.open_trade_count, 2);
    assert_eq!(usd.summary.winning_trade_count, 1);
    assert_eq!(usd.summary.losing_trade_count, 1);
    assert_eq!(usd.summary.breakeven_trade_count, 1);
    assert_eq!(usd.summary.unknown_outcome_trade_count, 0);
    assert_eq!(
        usd.summary.win_rate,
        WinRate::Calculated(dec("33.333333333333333333333333333"))
    );
    assert_eq!(usd.summary.realized_gross_pnl, dec("114"));
    assert_eq!(
        usd.summary.realized_commission,
        MonetaryAmount::Known(dec("8.5"))
    );
    assert_eq!(usd.summary.realized_fee, MonetaryAmount::Known(dec("4.5")));
    assert_eq!(usd.summary.realized_cost, MonetaryAmount::Known(dec("13")));
    assert_eq!(
        usd.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("101"))
    );
    assert_eq!(usd.summary.open_commission, MonetaryAmount::Known(dec("2")));
    assert_eq!(usd.summary.open_fee, MonetaryAmount::Known(dec("1")));
    assert_eq!(usd.summary.open_cost, MonetaryAmount::Known(dec("3")));
    assert_eq!(usd.summary.r_calculated_trade_count, 3);
    assert_eq!(usd.summary.r_unknown_trade_count, 0);
    assert_eq!(usd.summary.r_not_calculable_trade_count, 2);
    assert_eq!(usd.summary.total_r, RMultiple::Calculated(dec("1")));
    assert_eq!(
        usd.summary.average_r,
        RMultiple::Calculated(dec("0.3333333333333333333333333333"))
    );

    // Realized curve assertions
    let curve = &usd.realized_curve;
    assert_eq!(curve.points.len(), 4);
    assert!(!curve.has_unknown_net_segment);
    assert_eq!(curve.min_value, dec("0"));
    assert_eq!(curve.max_value, dec("114"));
    assert_eq!(curve.zero_y_permille, 1000);

    assert_eq!(curve.points[0].trade_id, "LIVE-A:SYN-IDX-H6:1");
    assert_eq!(curve.points[0].cumulative_realized_gross_pnl, dec("100"));
    assert_eq!(
        curve.points[0].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("97"))
    );
    assert_eq!(curve.points[0].x_permille, 250);

    assert_eq!(curve.points[1].trade_id, "LIVE-A:SYN-IDX-M6:1");
    assert_eq!(curve.points[1].cumulative_realized_gross_pnl, dec("60"));
    assert_eq!(
        curve.points[1].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );
    assert_eq!(curve.points[1].x_permille, 500);

    assert_eq!(curve.points[2].trade_id, "LIVE-B:SYN-MET:1");
    assert_eq!(curve.points[2].cumulative_realized_gross_pnl, dec("64"));
    assert_eq!(
        curve.points[2].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );
    assert_eq!(curve.points[2].x_permille, 750);

    assert_eq!(curve.points[3].trade_id, "LIVE-B:SYN-MET:2");
    assert_eq!(curve.points[3].cumulative_realized_gross_pnl, dec("114"));
    assert_eq!(
        curve.points[3].cumulative_realized_cost,
        MonetaryAmount::Known(dec("13"))
    );
    assert_eq!(
        curve.points[3].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("101"))
    );
    assert_eq!(curve.points[3].x_permille, 1000);
    assert_eq!(curve.points[3].gross_y_permille, 0);
    assert_eq!(curve.points[3].net_y_permille, Some(114));

    // Final curve cumulative values match summary exactly
    assert_eq!(
        curve.points.last().unwrap().cumulative_realized_gross_pnl,
        usd.summary.realized_gross_pnl
    );
    assert_eq!(
        curve.points.last().unwrap().cumulative_realized_cost,
        usd.summary.realized_cost
    );
    assert_eq!(
        curve.points.last().unwrap().cumulative_realized_net_pnl,
        usd.summary.realized_net_pnl
    );

    // Grouping by instrument: SYN-IDX (H6 + M6) and SYN-MET
    assert_eq!(usd.by_instrument.len(), 2);
    let syn_idx = &usd.by_instrument[0];
    assert_eq!(syn_idx.instrument, "SYN-IDX");
    assert_eq!(syn_idx.contracts, vec!["SYN-IDX-H6", "SYN-IDX-M6"]);
    assert_eq!(syn_idx.metrics.trade_count, 2);
    assert_eq!(syn_idx.metrics.win_rate, WinRate::Calculated(dec("50")));
    assert_eq!(syn_idx.metrics.realized_gross_pnl, dec("60"));
    assert_eq!(
        syn_idx.metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );
    assert_eq!(syn_idx.metrics.average_r, RMultiple::Calculated(dec("0.5")));
    // max_abs across instruments = max(60, 54, 54, 47) = 60
    assert_eq!(syn_idx.chart.gross_magnitude_permille, 1000);
    assert_eq!(syn_idx.chart.net_magnitude_permille, Some(900));

    let syn_met = &usd.by_instrument[1];
    assert_eq!(syn_met.instrument, "SYN-MET");
    assert_eq!(syn_met.contracts, vec!["SYN-MET"]);
    assert_eq!(syn_met.metrics.trade_count, 3);
    assert_eq!(syn_met.metrics.closed_trade_count, 1);
    assert_eq!(syn_met.metrics.open_trade_count, 2);
    assert_eq!(syn_met.metrics.win_rate, WinRate::Calculated(dec("0")));
    assert_eq!(syn_met.metrics.realized_gross_pnl, dec("54"));
    assert_eq!(
        syn_met.metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(syn_met.metrics.average_r, RMultiple::Calculated(dec("0")));
    assert_eq!(syn_met.chart.gross_magnitude_permille, 900);
    assert_eq!(syn_met.chart.net_magnitude_permille, Some(783));

    // Grouping by tag: Breakout, Morning, Reversal, Untagged (case-insensitive alpha, Untagged last)
    assert_eq!(usd.by_tag.len(), 4);
    assert_eq!(usd.by_tag[0].tag_name, "Breakout");
    assert_eq!(usd.by_tag[0].metrics.trade_count, 2); // T1 + T2 (dup tag deduped!)
    assert_eq!(
        usd.by_tag[0].metrics.win_rate,
        WinRate::Calculated(dec("50"))
    );
    assert_eq!(
        usd.by_tag[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );

    assert_eq!(usd.by_tag[1].tag_name, "Morning");
    assert_eq!(usd.by_tag[1].metrics.trade_count, 2); // T1 + T5 (open)
    assert_eq!(usd.by_tag[1].metrics.closed_trade_count, 1);
    assert_eq!(
        usd.by_tag[1].metrics.win_rate,
        WinRate::Calculated(dec("100"))
    );
    assert_eq!(
        usd.by_tag[1].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("97"))
    );

    assert_eq!(usd.by_tag[2].tag_name, "Reversal");
    assert_eq!(usd.by_tag[2].metrics.trade_count, 1); // T3
    assert_eq!(
        usd.by_tag[2].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("0"))
    );

    assert!(usd.by_tag[3].is_untagged);
    assert_eq!(usd.by_tag[3].tag_id, None);
    assert_eq!(usd.by_tag[3].tag_name, "Untagged");
    assert_eq!(usd.by_tag[3].metrics.trade_count, 1); // T4 (open with partial close)
    assert_eq!(usd.by_tag[3].metrics.win_rate, WinRate::NotCalculable);
    assert_eq!(
        usd.by_tag[3].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );

    // Grouping by account: LIVE-A and LIVE-B
    assert_eq!(usd.by_account.len(), 2);
    assert_eq!(usd.by_account[0].account_id, "LIVE-A");
    assert_eq!(usd.by_account[0].display_name, "Live Alpha");
    assert_eq!(usd.by_account[0].account_kind, ReportAccountKind::Live);
    assert!(!usd.by_account[0].is_simulation);
    assert_eq!(usd.by_account[0].metrics.trade_count, 3);
    assert_eq!(usd.by_account[0].metrics.realized_gross_pnl, dec("60"));
    assert_eq!(
        usd.by_account[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );

    assert_eq!(usd.by_account[1].account_id, "LIVE-B");
    assert_eq!(usd.by_account[1].display_name, "Live Beta");
    assert_eq!(usd.by_account[1].metrics.trade_count, 2);
    assert_eq!(usd.by_account[1].metrics.realized_gross_pnl, dec("54"));
    assert_eq!(
        usd.by_account[1].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );

    // Grouping by day: 2026-01-05 (T1, T2), 2026-01-06 (T3), 2026-01-07 (T4, T5)
    assert_eq!(usd.by_day.len(), 3);
    assert_eq!(usd.by_day[0].day_utc, "2026-01-05");
    assert_eq!(usd.by_day[0].metrics.trade_count, 2);
    assert_eq!(usd.by_day[0].metrics.realized_gross_pnl, dec("60"));
    assert_eq!(
        usd.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("54"))
    );

    assert_eq!(usd.by_day[1].day_utc, "2026-01-06");
    assert_eq!(usd.by_day[1].metrics.trade_count, 1);
    assert_eq!(usd.by_day[1].metrics.realized_gross_pnl, dec("4"));
    assert_eq!(
        usd.by_day[1].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("0"))
    );

    assert_eq!(usd.by_day[2].day_utc, "2026-01-07");
    assert_eq!(usd.by_day[2].metrics.trade_count, 2);
    assert_eq!(usd.by_day[2].metrics.realized_gross_pnl, dec("50"));
    assert_eq!(
        usd.by_day[2].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
}

#[test]
fn golden_simulation_separation_and_strict_currency_separation() {
    // 5 accounts across all 5 AccountKind variants and 3 currencies (USD, EUR, JPY):
    //   - LIVE-1  (live,  USD): +100 gross, 4 cost, +96 net
    //   - OTHER-1 (other, EUR): +50 gross,  2 cost, +48 net
    //   - SIM-1   (sim,   USD): +500 gross, 10 cost, +490 net
    //   - DEMO-1  (demo,  USD): -100 gross, 10 cost, -110 net
    //   - PAPER-1 (paper, JPY): +10000 gross, 200 cost, +9800 net
    //
    // Default (separate_simulation_accounts = true):
    //   - Section 0 (Live): LIVE-1 (USD: +96 net) + OTHER-1 (EUR: +48 net) -> 2 separate currencies!
    //   - Section 1 (Simulation): SIM-1 + DEMO-1 (USD: +380 net, 50% win rate) + PAPER-1 (JPY: +9800 net)
    //   - USD live (+96) is NEVER summed with USD sim (+380).
    //   - USD, EUR, JPY are NEVER summed together.
    //
    // Combined (separate_simulation_accounts = false):
    //   - Section 0 (Combined):
    //     - EUR: +48 net (1 trade)
    //     - JPY: +9800 net (1 trade)
    //     - USD: 96 + 490 - 110 = +476 net (3 trades, 2 wins -> 66.666666666666666666666666667%)

    let make_closed = |id: &str,
                       acc: &str,
                       kind: ReportAccountKind,
                       cur: &str,
                       gross: &str,
                       cost: &str,
                       net: &str,
                       closed_ts: &str| {
        ReportTradeInput {
            trade_id: id.to_string(),
            account_id: acc.to_string(),
            account_display_name: acc.to_string(),
            account_kind: kind,
            contract: format!("SYN-{cur}"),
            instrument: format!("SYN-{cur}"),
            currency: cur.to_string(),
            status: TradeStatus::Closed,
            opened_at: ts("2026-01-05T10:00:00Z"),
            closed_at: Some(ts(closed_ts)),
            last_exit_at: Some(ts(closed_ts)),
            exit_quantity: dec("1"),
            realized_gross_pnl: dec(gross),
            realized_commission: MonetaryAmount::Known(dec(cost)),
            realized_fee: MonetaryAmount::Known(dec("0")),
            realized_cost: MonetaryAmount::Known(dec(cost)),
            realized_net_pnl: MonetaryAmount::Known(dec(net)),
            open_commission: MonetaryAmount::Known(dec("0")),
            open_fee: MonetaryAmount::Known(dec("0")),
            open_cost: MonetaryAmount::Known(dec("0")),
            r_multiple: RMultiple::NotCalculable,
            has_missing_fee: false,
            has_missing_cost: false,
            tags: Vec::new(),
            realized_events: Vec::new(),
        }
    };

    let trades = vec![
        make_closed(
            "T-LIVE-USD",
            "LIVE-1",
            ReportAccountKind::Live,
            "USD",
            "100",
            "4",
            "96",
            "2026-01-05T11:00:00Z",
        ),
        make_closed(
            "T-OTHER-EUR",
            "OTHER-1",
            ReportAccountKind::Other,
            "EUR",
            "50",
            "2",
            "48",
            "2026-01-05T12:00:00Z",
        ),
        make_closed(
            "T-SIM-USD",
            "SIM-1",
            ReportAccountKind::Sim,
            "USD",
            "500",
            "10",
            "490",
            "2026-01-05T13:00:00Z",
        ),
        make_closed(
            "T-DEMO-USD",
            "DEMO-1",
            ReportAccountKind::Demo,
            "USD",
            "-100",
            "10",
            "-110",
            "2026-01-05T14:00:00Z",
        ),
        make_closed(
            "T-PAPER-JPY",
            "PAPER-1",
            ReportAccountKind::Paper,
            "JPY",
            "10000",
            "200",
            "9800",
            "2026-01-05T15:00:00Z",
        ),
    ];

    let separated =
        calculate_trade_report(&trades, &ReportOptions::default()).expect("separated report");
    assert!(separated.separate_simulation_accounts);
    assert_eq!(separated.total_trade_count, 5);
    assert_eq!(separated.live_trade_count, 2);
    assert_eq!(separated.simulation_trade_count, 3);
    assert_eq!(separated.currencies, vec!["EUR", "JPY", "USD"]);
    assert_eq!(separated.sections.len(), 2);

    let live_sec = &separated.sections[0];
    assert_eq!(live_sec.scope, ReportAccountScope::Live);
    assert!(!live_sec.is_simulation);
    assert_eq!(live_sec.trade_count, 2);
    assert_eq!(live_sec.currencies.len(), 2);
    assert_eq!(live_sec.currencies[0].currency, "EUR");
    assert_eq!(
        live_sec.currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("48"))
    );
    assert_eq!(live_sec.currencies[1].currency, "USD");
    assert_eq!(
        live_sec.currencies[1].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("96"))
    );

    let sim_sec = &separated.sections[1];
    assert_eq!(sim_sec.scope, ReportAccountScope::Simulation);
    assert!(sim_sec.is_simulation);
    assert_eq!(sim_sec.trade_count, 3);
    assert_eq!(sim_sec.currencies.len(), 2);
    assert_eq!(sim_sec.currencies[0].currency, "JPY");
    assert_eq!(
        sim_sec.currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("9800"))
    );
    assert_eq!(sim_sec.currencies[1].currency, "USD");
    assert_eq!(sim_sec.currencies[1].summary.realized_gross_pnl, dec("400"));
    assert_eq!(
        sim_sec.currencies[1].summary.realized_cost,
        MonetaryAmount::Known(dec("20"))
    );
    assert_eq!(
        sim_sec.currencies[1].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("380"))
    );
    assert_eq!(
        sim_sec.currencies[1].summary.win_rate,
        WinRate::Calculated(dec("50"))
    );

    // Opt-in combined mode still keeps currencies strictly separate!
    let combined = calculate_trade_report(
        &trades,
        &ReportOptions {
            separate_simulation_accounts: false,
        },
    )
    .expect("combined report");
    assert!(!combined.separate_simulation_accounts);
    assert_eq!(combined.sections.len(), 1);
    assert_eq!(combined.sections[0].scope, ReportAccountScope::Combined);
    assert_eq!(combined.sections[0].currencies.len(), 3);
    assert_eq!(combined.sections[0].currencies[0].currency, "EUR");
    assert_eq!(combined.sections[0].currencies[1].currency, "JPY");
    assert_eq!(combined.sections[0].currencies[2].currency, "USD");
    let combined_usd = &combined.sections[0].currencies[2];
    assert_eq!(combined_usd.summary.trade_count, 3);
    assert_eq!(combined_usd.summary.realized_gross_pnl, dec("500"));
    assert_eq!(
        combined_usd.summary.realized_cost,
        MonetaryAmount::Known(dec("24"))
    );
    assert_eq!(
        combined_usd.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("476"))
    );
    assert_eq!(
        combined_usd.summary.win_rate,
        WinRate::Calculated(dec("66.666666666666666666666666667"))
    );
}

#[test]
fn golden_missing_costs_propagate_to_summary_win_rate_average_r_and_curve() {
    // Three USD trades on DEMO-A:
    //   1. T1 (2026-01-05): closed, gross = +40, comm = 2, fee = 1, cost = 3, net = +37, R = +2
    //   2. T2 (2026-01-06): closed, gross = -20, comm = 2, fee = MISSING -> cost = Unknown, net = Unknown, R = Unknown
    //   3. T3 (2026-01-07): closed, gross = +30, comm = 2, fee = 1, cost = 3, net = +27, R = +1.5
    //
    // Plus one EUR open trade with zero exits and missing fee:
    //   4. T4 (2026-01-07): open, exit_qty = 0, gross = 0, realized_cost = Known(0), realized_net = Known(0),
    //                       open_comm = Known(1), open_fee = Unknown, open_cost = Unknown, has_missing_fee = true
    //
    // Expected USD summary:
    //   - missing_cost_trade_count = 1, missing_fee_trade_count = 1, missing_realized_cost_trade_count = 1
    //   - realized_gross_pnl = 40 - 20 + 30 = +50 (still exact!)
    //   - realized_commission = Known(6) (commissions were all present!)
    //   - realized_fee = Unknown, realized_cost = Unknown, realized_net_pnl = Unknown
    //   - winning = 2, losing = 0, breakeven = 0, unknown_outcome = 1 -> win_rate = Unknown
    //   - r_calculated = 2, r_unknown = 1 -> total_r = Unknown, average_r = Unknown
    //   - Curve:
    //     - Point 1: cum_gross = 40, cum_net = Known(37), net_y_permille = Some(...)
    //     - Point 2: cum_gross = 20, cum_net = Unknown,   net_y_permille = None
    //     - Point 3: cum_gross = 50, cum_net = Unknown,   net_y_permille = None
    //     - has_unknown_net_segment = true
    //
    // Expected EUR summary:
    //   - missing_cost_trade_count = 1, missing_fee_trade_count = 1, missing_open_cost_trade_count = 1
    //   - missing_realized_cost_trade_count = 0
    //   - realized_cost = Known(0), realized_net_pnl = Known(0)
    //   - open_fee = Unknown, open_cost = Unknown
    //   - realized_curve.points is empty!

    let trades = vec![
        ReportTradeInput {
            trade_id: "DEMO-A:SYN-IDX:1".to_string(),
            account_id: "DEMO-A".to_string(),
            account_display_name: "Demo A".to_string(),
            account_kind: ReportAccountKind::Demo,
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            status: TradeStatus::Closed,
            opened_at: ts("2026-01-05T14:00:00Z"),
            closed_at: Some(ts("2026-01-05T14:30:00Z")),
            last_exit_at: Some(ts("2026-01-05T14:30:00Z")),
            exit_quantity: dec("1"),
            realized_gross_pnl: dec("40"),
            realized_commission: MonetaryAmount::Known(dec("2")),
            realized_fee: MonetaryAmount::Known(dec("1")),
            realized_cost: MonetaryAmount::Known(dec("3")),
            realized_net_pnl: MonetaryAmount::Known(dec("37")),
            open_commission: MonetaryAmount::Known(dec("0")),
            open_fee: MonetaryAmount::Known(dec("0")),
            open_cost: MonetaryAmount::Known(dec("0")),
            r_multiple: RMultiple::Calculated(dec("2")),
            has_missing_fee: false,
            has_missing_cost: false,
            tags: vec![tag(1, "Clean")],
            realized_events: Vec::new(),
        },
        ReportTradeInput {
            trade_id: "DEMO-A:SYN-IDX:2".to_string(),
            account_id: "DEMO-A".to_string(),
            account_display_name: "Demo A".to_string(),
            account_kind: ReportAccountKind::Demo,
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            status: TradeStatus::Closed,
            opened_at: ts("2026-01-06T14:00:00Z"),
            closed_at: Some(ts("2026-01-06T14:30:00Z")),
            last_exit_at: Some(ts("2026-01-06T14:30:00Z")),
            exit_quantity: dec("1"),
            realized_gross_pnl: dec("-20"),
            realized_commission: MonetaryAmount::Known(dec("2")),
            realized_fee: MonetaryAmount::Unknown,
            realized_cost: MonetaryAmount::Unknown,
            realized_net_pnl: MonetaryAmount::Unknown,
            open_commission: MonetaryAmount::Known(dec("0")),
            open_fee: MonetaryAmount::Known(dec("0")),
            open_cost: MonetaryAmount::Known(dec("0")),
            r_multiple: RMultiple::Unknown,
            has_missing_fee: true,
            has_missing_cost: true,
            tags: vec![tag(2, "MissingFee")],
            realized_events: Vec::new(),
        },
        ReportTradeInput {
            trade_id: "DEMO-A:SYN-IDX:3".to_string(),
            account_id: "DEMO-A".to_string(),
            account_display_name: "Demo A".to_string(),
            account_kind: ReportAccountKind::Demo,
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            status: TradeStatus::Closed,
            opened_at: ts("2026-01-07T14:00:00Z"),
            closed_at: Some(ts("2026-01-07T14:30:00Z")),
            last_exit_at: Some(ts("2026-01-07T14:30:00Z")),
            exit_quantity: dec("1"),
            realized_gross_pnl: dec("30"),
            realized_commission: MonetaryAmount::Known(dec("2")),
            realized_fee: MonetaryAmount::Known(dec("1")),
            realized_cost: MonetaryAmount::Known(dec("3")),
            realized_net_pnl: MonetaryAmount::Known(dec("27")),
            open_commission: MonetaryAmount::Known(dec("0")),
            open_fee: MonetaryAmount::Known(dec("0")),
            open_cost: MonetaryAmount::Known(dec("0")),
            r_multiple: RMultiple::Calculated(dec("1.5")),
            has_missing_fee: false,
            has_missing_cost: false,
            tags: vec![tag(1, "Clean")],
            realized_events: Vec::new(),
        },
        ReportTradeInput {
            trade_id: "DEMO-A:SYN-EUR:1".to_string(),
            account_id: "DEMO-A".to_string(),
            account_display_name: "Demo A".to_string(),
            account_kind: ReportAccountKind::Demo,
            contract: "SYN-EUR".to_string(),
            instrument: "SYN-EUR".to_string(),
            currency: "EUR".to_string(),
            status: TradeStatus::Open,
            opened_at: ts("2026-01-07T15:00:00Z"),
            closed_at: None,
            last_exit_at: None,
            exit_quantity: dec("0"),
            realized_gross_pnl: dec("0"),
            realized_commission: MonetaryAmount::Known(dec("0")),
            realized_fee: MonetaryAmount::Known(dec("0")),
            realized_cost: MonetaryAmount::Known(dec("0")),
            realized_net_pnl: MonetaryAmount::Known(dec("0")),
            open_commission: MonetaryAmount::Known(dec("1")),
            open_fee: MonetaryAmount::Unknown,
            open_cost: MonetaryAmount::Unknown,
            r_multiple: RMultiple::NotCalculable,
            has_missing_fee: true,
            has_missing_cost: true,
            tags: vec![],
            realized_events: Vec::new(),
        },
    ];

    let report = calculate_trade_report(&trades, &ReportOptions::default()).expect("report ok");
    assert_eq!(report.total_trade_count, 4);
    assert_eq!(report.missing_cost_trade_count, 2);
    assert_eq!(report.missing_fee_trade_count, 2);
    assert_eq!(report.sections.len(), 1);
    let sim = &report.sections[0];
    assert_eq!(sim.scope, ReportAccountScope::Simulation);

    let eur = &sim.currencies[0];
    assert_eq!(eur.currency, "EUR");
    assert_eq!(eur.summary.missing_cost_trade_count, 1);
    assert_eq!(eur.summary.missing_open_cost_trade_count, 1);
    assert_eq!(eur.summary.missing_realized_cost_trade_count, 0);
    assert_eq!(eur.summary.open_cost, MonetaryAmount::Unknown);
    assert_eq!(eur.summary.realized_cost, MonetaryAmount::Known(dec("0")));
    assert_eq!(
        eur.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("0"))
    );
    assert_eq!(eur.summary.win_rate, WinRate::NotCalculable);
    assert!(eur.realized_curve.points.is_empty());

    let usd = &sim.currencies[1];
    assert_eq!(usd.currency, "USD");
    assert_eq!(usd.summary.missing_cost_trade_count, 1);
    assert_eq!(usd.summary.missing_fee_trade_count, 1);
    assert_eq!(usd.summary.missing_realized_cost_trade_count, 1);
    assert_eq!(usd.summary.realized_gross_pnl, dec("50"));
    assert_eq!(
        usd.summary.realized_commission,
        MonetaryAmount::Known(dec("6"))
    );
    assert_eq!(usd.summary.realized_fee, MonetaryAmount::Unknown);
    assert_eq!(usd.summary.realized_cost, MonetaryAmount::Unknown);
    assert_eq!(usd.summary.realized_net_pnl, MonetaryAmount::Unknown);
    assert_eq!(usd.summary.winning_trade_count, 2);
    assert_eq!(usd.summary.unknown_outcome_trade_count, 1);
    assert_eq!(usd.summary.win_rate, WinRate::Unknown);
    assert_eq!(usd.summary.r_calculated_trade_count, 2);
    assert_eq!(usd.summary.r_unknown_trade_count, 1);
    assert_eq!(usd.summary.total_r, RMultiple::Unknown);
    assert_eq!(usd.summary.average_r, RMultiple::Unknown);

    // Realized curve tracks exact gross throughout and stops net at Unknown point
    assert!(usd.realized_curve.has_unknown_net_segment);
    assert_eq!(usd.realized_curve.points.len(), 3);
    assert_eq!(
        usd.realized_curve.points[0].cumulative_realized_gross_pnl,
        dec("40")
    );
    assert_eq!(
        usd.realized_curve.points[0].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("37"))
    );
    assert!(usd.realized_curve.points[0].net_y_permille.is_some());

    assert_eq!(
        usd.realized_curve.points[1].cumulative_realized_gross_pnl,
        dec("20")
    );
    assert_eq!(
        usd.realized_curve.points[1].cumulative_realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert_eq!(usd.realized_curve.points[1].net_y_permille, None);
    assert!(usd.realized_curve.points[1].has_missing_cost);

    assert_eq!(
        usd.realized_curve.points[2].cumulative_realized_gross_pnl,
        dec("50")
    );
    assert_eq!(
        usd.realized_curve.points[2].cumulative_realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert_eq!(usd.realized_curve.points[2].net_y_permille, None);

    // Tag grouping isolates the missing-fee trade to its own tag while "Clean" remains fully known!
    assert_eq!(usd.by_tag[0].tag_name, "Clean");
    assert_eq!(
        usd.by_tag[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("64"))
    );
    assert_eq!(
        usd.by_tag[0].metrics.win_rate,
        WinRate::Calculated(dec("100"))
    );
    assert_eq!(
        usd.by_tag[0].metrics.average_r,
        RMultiple::Calculated(dec("1.75"))
    );
    assert_eq!(usd.by_tag[1].tag_name, "MissingFee");
    assert_eq!(
        usd.by_tag[1].metrics.realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert_eq!(usd.by_tag[1].metrics.win_rate, WinRate::Unknown);
    assert_eq!(usd.by_tag[1].metrics.average_r, RMultiple::Unknown);
    assert_eq!(usd.by_tag[1].chart.net_magnitude_permille, None);
}

#[test]
fn golden_report_serializes_all_decimals_as_exact_strings_and_rejects_overflow() {
    let base_trade = ReportTradeInput {
        trade_id: "LIVE-A:SYN-IDX:1".to_string(),
        account_id: "LIVE-A".to_string(),
        account_display_name: "Live A".to_string(),
        account_kind: ReportAccountKind::Live,
        contract: "SYN-IDX".to_string(),
        instrument: "SYN-IDX".to_string(),
        currency: "USD".to_string(),
        status: TradeStatus::Closed,
        opened_at: ts("2026-01-05T14:00:00Z"),
        closed_at: Some(ts("2026-01-05T14:15:00Z")),
        last_exit_at: Some(ts("2026-01-05T14:15:00Z")),
        exit_quantity: dec("1"),
        realized_gross_pnl: dec("12.345"),
        realized_commission: MonetaryAmount::Known(dec("0.345")),
        realized_fee: MonetaryAmount::Known(dec("0")),
        realized_cost: MonetaryAmount::Known(dec("0.345")),
        realized_net_pnl: MonetaryAmount::Known(dec("12")),
        open_commission: MonetaryAmount::Known(dec("0")),
        open_fee: MonetaryAmount::Known(dec("0")),
        open_cost: MonetaryAmount::Known(dec("0")),
        r_multiple: RMultiple::Calculated(dec("1.5")),
        has_missing_fee: false,
        has_missing_cost: false,
        tags: vec![],
        realized_events: Vec::new(),
    };

    let report =
        calculate_trade_report(std::slice::from_ref(&base_trade), &ReportOptions::default())
            .expect("ok");
    let json = serde_json::to_value(&report).expect("serialize report");
    let summary = &json["sections"][0]["currencies"][0]["summary"];
    assert_eq!(summary["realizedGrossPnl"], "12.345");
    assert_eq!(summary["realizedNetPnl"]["value"], "12");
    assert_eq!(summary["winRate"]["state"], "calculated");
    assert_eq!(summary["winRate"]["value"], "100");
    assert_eq!(summary["averageR"]["state"], "calculated");
    assert_eq!(summary["averageR"]["value"], "1.5");

    // Overflow backstop: two Decimal::MAX gross trades must return ArithmeticOverflow.
    let overflow_trade_1 = ReportTradeInput {
        realized_gross_pnl: Decimal::MAX,
        realized_net_pnl: MonetaryAmount::Known(Decimal::MAX),
        ..base_trade.clone()
    };
    let overflow_trade_2 = ReportTradeInput {
        trade_id: "LIVE-A:SYN-IDX:2".to_string(),
        realized_gross_pnl: Decimal::MAX,
        realized_net_pnl: MonetaryAmount::Known(Decimal::MAX),
        ..base_trade
    };
    let err = calculate_trade_report(
        &[overflow_trade_1, overflow_trade_2],
        &ReportOptions::default(),
    )
    .expect_err("must reject Decimal::MAX overflow");
    assert!(matches!(err, LedgerError::ArithmeticOverflow { .. }));
}

#[test]
fn golden_realized_curve_geometry_handles_mixed_negative_single_and_flat_zero() {
    let make_trade =
        |id: &str, closed: &str, gross: &str, cost: &str, net: &str| ReportTradeInput {
            trade_id: id.to_string(),
            account_id: "LIVE-A".to_string(),
            account_display_name: "Live A".to_string(),
            account_kind: ReportAccountKind::Live,
            contract: "SYN-IDX".to_string(),
            instrument: "SYN-IDX".to_string(),
            currency: "USD".to_string(),
            status: TradeStatus::Closed,
            opened_at: ts("2026-01-05T10:00:00Z"),
            closed_at: Some(ts(closed)),
            last_exit_at: Some(ts(closed)),
            exit_quantity: dec("1"),
            realized_gross_pnl: dec(gross),
            realized_commission: MonetaryAmount::Known(dec(cost)),
            realized_fee: MonetaryAmount::Known(dec("0")),
            realized_cost: MonetaryAmount::Known(dec(cost)),
            realized_net_pnl: MonetaryAmount::Known(dec(net)),
            open_commission: MonetaryAmount::Known(dec("0")),
            open_fee: MonetaryAmount::Known(dec("0")),
            open_cost: MonetaryAmount::Known(dec("0")),
            r_multiple: RMultiple::NotCalculable,
            has_missing_fee: false,
            has_missing_cost: false,
            tags: vec![],
            realized_events: Vec::new(),
        };

    // Mixed positive -> negative curve:
    //   Point 1: gross +40, net +38
    //   Point 2: gross -60 -> cum_gross -20; net -62 -> cum_net -24
    //   min_value = -24, max_value = +40, span = 64
    //   zero_y_permille = round((40 - 0) * 1000 / 64) = round(625) = 625
    //   Point 1: x = 500, gross_y = 0, net_y = round(2 * 1000 / 64) = round(31.25) = 31
    //   Point 2: x = 1000, gross_y = round(60 * 1000 / 64) = round(937.5) = 938 (round-half-even!), net_y = 1000
    let mixed = calculate_trade_report(
        &[
            make_trade("T1", "2026-01-05T11:00:00Z", "40", "2", "38"),
            make_trade("T2", "2026-01-05T12:00:00Z", "-60", "2", "-62"),
        ],
        &ReportOptions::default(),
    )
    .expect("mixed curve report");
    let curve = &mixed.sections[0].currencies[0].realized_curve;
    assert_eq!(curve.min_value, dec("-24"));
    assert_eq!(curve.max_value, dec("40"));
    assert_eq!(curve.zero_y_permille, 625);
    assert_eq!(curve.points[0].x_permille, 500);
    assert_eq!(curve.points[0].gross_y_permille, 0);
    assert_eq!(curve.points[0].net_y_permille, Some(31));
    assert_eq!(curve.points[1].x_permille, 1000);
    assert_eq!(curve.points[1].gross_y_permille, 938);
    assert_eq!(curve.points[1].net_y_permille, Some(1000));

    // Flat zero curve (gross = 0, cost = 0, net = 0)
    let flat = calculate_trade_report(
        &[make_trade("T0", "2026-01-05T11:00:00Z", "0", "0", "0")],
        &ReportOptions::default(),
    )
    .expect("flat zero report");
    let flat_curve = &flat.sections[0].currencies[0].realized_curve;
    assert_eq!(flat_curve.min_value, dec("0"));
    assert_eq!(flat_curve.max_value, dec("0"));
    assert_eq!(flat_curve.zero_y_permille, 500);
    assert_eq!(flat_curve.points[0].x_permille, 1000);
    assert_eq!(flat_curve.points[0].gross_y_permille, 500);
    assert_eq!(flat_curve.points[0].net_y_permille, Some(500));

    // Validation: invalid currency rejected
    let mut bad = make_trade("TBAD", "2026-01-05T11:00:00Z", "10", "0", "10");
    bad.currency = "usd".to_string();
    assert!(matches!(
        calculate_trade_report(&[bad], &ReportOptions::default()),
        Err(LedgerError::InvalidCurrency { .. })
    ));
}

#[test]
fn golden_multi_day_partial_exits_preserve_historical_daily_results_and_curve_points() {
    // Regression test for multi-day partial exits:
    //   Buy 2 @ 100 (mult = 5, comm = 2.00, fee = 1.00) on 2026-01-05
    //   Sell 1 @ 110 (comm = 1.00, fee = 0.50) on 2026-01-05 -> partial realized gross = +50, cost = 3, net = +47
    //   Sell 1 @ 95  (comm = 1.00, fee = 0.50) on 2026-01-06 -> final realized gross   = -25, cost = 3, net = -28
    //
    // Expected BEFORE closing exit (after Jan 5 partial sell):
    //   - Summary: trade_count = 1 (0 closed, 1 open), realized_gross = +50, realized_cost = 3, realized_net = +47
    //   - by_day:  2026-01-05 -> realized_gross = +50, realized_cost = 3, realized_net = +47
    //   - curve:   1 point (2026-01-05): cum_gross = +50, cum_net = +47
    //
    // Expected AFTER closing exit (after Jan 6 final sell):
    //   - Summary: trade_count = 1 (1 closed, 0 open), realized_gross = +25, realized_cost = 6, realized_net = +19,
    //              realized_commission = 4, realized_fee = 2, win_rate = 100%, average_r = 1R (risk = 19)
    //   - has_multi_day_trade_overlap = true
    //   - by_day:
    //       - 2026-01-05: realized_gross = +50, realized_comm = 2, realized_fee = 1, realized_cost = 3, realized_net = +47
    //                     (historical Jan 5 result is preserved unchanged!)
    //       - 2026-01-06: realized_gross = -25, realized_comm = 2, realized_fee = 1, realized_cost = 3, realized_net = -28
    //   - realized_curve:
    //       - Point 1 (2026-01-05, fill SELL-1): event gross +50, cum gross +50, cum cost 3, cum net +47
    //       - Point 2 (2026-01-06, fill SELL-2): event gross -25, cum gross +25, cum cost 6, cum net +19
    //   - Overall sum across days == summary totals!

    let contracts = [contract("SYN-IDX", "SYN-IDX", "USD", "5")];
    let buy_open = make_fill(
        "BUY-1",
        Some(1),
        "2026-01-05T14:00:00Z",
        "LIVE-A",
        "SYN-IDX",
        Side::Buy,
        "2",
        "100",
        Some("2.00"),
        Some("1.00"),
    );
    let partial_exit = make_fill(
        "SELL-1",
        Some(2),
        "2026-01-05T15:30:00Z",
        "LIVE-A",
        "SYN-IDX",
        Side::Sell,
        "1",
        "110",
        Some("1.00"),
        Some("0.50"),
    );
    let final_exit = make_fill(
        "SELL-2",
        Some(1),
        "2026-01-06T14:30:00Z",
        "LIVE-A",
        "SYN-IDX",
        Side::Sell,
        "1",
        "95",
        Some("1.00"),
        Some("0.50"),
    );
    let risks = [TradeRisk {
        trade_id: "LIVE-A:SYN-IDX:1".to_string(),
        currency: "USD".to_string(),
        initial_risk: Some(dec("19")),
    }];

    // Snapshot 1: after Jan 5 partial exit (still open)
    let calc_open = calculate_positions_and_trades_with_risks(
        &[buy_open.clone(), partial_exit.clone()],
        &contracts,
        &risks,
    )
    .expect("calc open");
    let open_inputs = vec![ReportTradeInput::from_trade(
        &calc_open.trades[0],
        "Live Alpha",
        ReportAccountKind::Live,
        vec![],
    )];
    let open_report =
        calculate_trade_report(&open_inputs, &ReportOptions::default()).expect("open report");
    let open_usd = &open_report.sections[0].currencies[0];
    assert!(!open_usd.has_multi_day_trade_overlap);
    assert_eq!(open_usd.by_day.len(), 1);
    assert_eq!(open_usd.by_day[0].day_utc, "2026-01-05");
    assert_eq!(open_usd.by_day[0].metrics.realized_gross_pnl, dec("50"));
    assert_eq!(
        open_usd.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(open_usd.realized_curve.points.len(), 1);
    assert_eq!(
        open_usd.realized_curve.points[0].cumulative_realized_gross_pnl,
        dec("50")
    );

    // Snapshot 2: after Jan 6 closing exit
    let calc_closed = calculate_positions_and_trades_with_risks(
        &[buy_open, partial_exit, final_exit],
        &contracts,
        &risks,
    )
    .expect("calc closed");
    let closed_inputs = vec![ReportTradeInput::from_trade(
        &calc_closed.trades[0],
        "Live Alpha",
        ReportAccountKind::Live,
        vec![],
    )];
    let closed_report =
        calculate_trade_report(&closed_inputs, &ReportOptions::default()).expect("closed report");
    let usd = &closed_report.sections[0].currencies[0];

    // Overall totals remain unchanged
    assert_eq!(usd.summary.trade_count, 1);
    assert_eq!(usd.summary.closed_trade_count, 1);
    assert_eq!(usd.summary.open_trade_count, 0);
    assert_eq!(usd.summary.realized_gross_pnl, dec("25"));
    assert_eq!(
        usd.summary.realized_commission,
        MonetaryAmount::Known(dec("4"))
    );
    assert_eq!(usd.summary.realized_fee, MonetaryAmount::Known(dec("2")));
    assert_eq!(usd.summary.realized_cost, MonetaryAmount::Known(dec("6")));
    assert_eq!(
        usd.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("19"))
    );
    assert_eq!(usd.summary.win_rate, WinRate::Calculated(dec("100")));
    assert_eq!(usd.summary.average_r, RMultiple::Calculated(dec("1")));
    assert!(usd.has_multi_day_trade_overlap);

    // Daily attribution preserves Jan 5 (+50 gross / +47 net) and attributes Jan 6 (-25 gross / -28 net)
    assert_eq!(usd.by_day.len(), 2);
    assert_eq!(usd.by_day[0].day_utc, "2026-01-05");
    assert_eq!(usd.by_day[0].metrics.trade_count, 1);
    assert_eq!(usd.by_day[0].metrics.closed_trade_count, 0);
    assert_eq!(usd.by_day[0].metrics.realized_gross_pnl, dec("50"));
    assert_eq!(
        usd.by_day[0].metrics.realized_commission,
        MonetaryAmount::Known(dec("2"))
    );
    assert_eq!(
        usd.by_day[0].metrics.realized_fee,
        MonetaryAmount::Known(dec("1"))
    );
    assert_eq!(
        usd.by_day[0].metrics.realized_cost,
        MonetaryAmount::Known(dec("3"))
    );
    assert_eq!(
        usd.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(usd.by_day[0].metrics.win_rate, WinRate::NotCalculable);

    assert_eq!(usd.by_day[1].day_utc, "2026-01-06");
    assert_eq!(usd.by_day[1].metrics.trade_count, 1);
    assert_eq!(usd.by_day[1].metrics.closed_trade_count, 1);
    assert_eq!(usd.by_day[1].metrics.realized_gross_pnl, dec("-25"));
    assert_eq!(
        usd.by_day[1].metrics.realized_commission,
        MonetaryAmount::Known(dec("2"))
    );
    assert_eq!(
        usd.by_day[1].metrics.realized_fee,
        MonetaryAmount::Known(dec("1"))
    );
    assert_eq!(
        usd.by_day[1].metrics.realized_cost,
        MonetaryAmount::Known(dec("3"))
    );
    assert_eq!(
        usd.by_day[1].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("-28"))
    );
    assert_eq!(
        usd.by_day[1].metrics.win_rate,
        WinRate::Calculated(dec("100"))
    );
    assert_eq!(
        usd.by_day[1].metrics.average_r,
        RMultiple::Calculated(dec("1"))
    );

    // Realized result curve has both exit executions: +50 then +25 gross (+47 then +19 net)
    assert_eq!(usd.realized_curve.points.len(), 2);
    assert_eq!(usd.realized_curve.points[0].fill_id, "SELL-1");
    assert_eq!(usd.realized_curve.points[0].day_utc, "2026-01-05");
    assert_eq!(
        usd.realized_curve.points[0].trade_realized_gross_pnl,
        dec("50")
    );
    assert_eq!(
        usd.realized_curve.points[0].cumulative_realized_gross_pnl,
        dec("50")
    );
    assert_eq!(
        usd.realized_curve.points[0].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );

    assert_eq!(usd.realized_curve.points[1].fill_id, "SELL-2");
    assert_eq!(usd.realized_curve.points[1].day_utc, "2026-01-06");
    assert_eq!(
        usd.realized_curve.points[1].trade_realized_gross_pnl,
        dec("-25")
    );
    assert_eq!(
        usd.realized_curve.points[1].cumulative_realized_gross_pnl,
        dec("25")
    );
    assert_eq!(
        usd.realized_curve.points[1].cumulative_realized_cost,
        MonetaryAmount::Known(dec("6"))
    );
    assert_eq!(
        usd.realized_curve.points[1].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("19"))
    );
    assert_eq!(usd.realized_curve.min_value, dec("0"));
    assert_eq!(usd.realized_curve.max_value, dec("50"));
}

#[test]
fn golden_multi_day_partial_exit_isolates_missing_fee_to_exit_day_and_conserves_repeating_thirds() {
    let contracts = [contract("SYN-IDX", "SYN-IDX", "USD", "5")];
    // Part A: Missing fee on Day 2 exit only must NOT turn Day 1's known net into Unknown.
    let fills_missing_day2 = vec![
        make_fill(
            "M-BUY",
            Some(1),
            "2026-01-05T14:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Buy,
            "2",
            "100",
            Some("2.00"),
            Some("1.00"),
        ),
        make_fill(
            "M-SELL-1",
            Some(2),
            "2026-01-05T15:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "110",
            Some("1.00"),
            Some("0.50"),
        ),
        make_fill(
            "M-SELL-2",
            Some(1),
            "2026-01-06T15:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "95",
            Some("1.00"),
            None,
        ),
    ];
    let calc_m = calculate_positions_and_trades_with_risks(&fills_missing_day2, &contracts, &[])
        .expect("calc missing day 2");
    let report_m = calculate_trade_report(
        &[ReportTradeInput::from_trade(
            &calc_m.trades[0],
            "Live Alpha",
            ReportAccountKind::Live,
            vec![],
        )],
        &ReportOptions::default(),
    )
    .expect("report missing day 2");
    let usd_m = &report_m.sections[0].currencies[0];
    assert_eq!(usd_m.summary.realized_gross_pnl, dec("25"));
    assert_eq!(usd_m.summary.realized_net_pnl, MonetaryAmount::Unknown);
    assert_eq!(usd_m.by_day[0].day_utc, "2026-01-05");
    assert_eq!(
        usd_m.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(usd_m.by_day[0].metrics.missing_cost_trade_count, 0);
    assert_eq!(usd_m.by_day[1].day_utc, "2026-01-06");
    assert_eq!(usd_m.by_day[1].metrics.realized_gross_pnl, dec("-25"));
    assert_eq!(
        usd_m.by_day[1].metrics.realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert_eq!(usd_m.by_day[1].metrics.missing_cost_trade_count, 1);
    assert!(usd_m.realized_curve.has_unknown_net_segment);
    assert_eq!(
        usd_m.realized_curve.points[0].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(
        usd_m.realized_curve.points[1].cumulative_realized_net_pnl,
        MonetaryAmount::Unknown
    );

    // Part B: 3-way repeating 1/3 cost split across 3 days conserves to 0 ULP!
    let fills_thirds = vec![
        make_fill(
            "T3-BUY",
            Some(1),
            "2026-01-05T10:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Buy,
            "3",
            "100",
            Some("0.10"),
            Some("0.00"),
        ),
        make_fill(
            "T3-S1",
            Some(1),
            "2026-01-05T11:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "102",
            Some("0.00"),
            Some("0.00"),
        ),
        make_fill(
            "T3-S2",
            Some(1),
            "2026-01-06T11:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "102",
            Some("0.00"),
            Some("0.00"),
        ),
        make_fill(
            "T3-S3",
            Some(1),
            "2026-01-07T11:00:00Z",
            "LIVE-A",
            "SYN-IDX",
            Side::Sell,
            "1",
            "102",
            Some("0.00"),
            Some("0.00"),
        ),
    ];
    let calc_t3 =
        calculate_positions_and_trades_with_risks(&fills_thirds, &contracts, &[]).expect("calc t3");
    let report_t3 = calculate_trade_report(
        &[ReportTradeInput::from_trade(
            &calc_t3.trades[0],
            "Live Alpha",
            ReportAccountKind::Live,
            vec![],
        )],
        &ReportOptions::default(),
    )
    .expect("report t3");
    let usd_t3 = &report_t3.sections[0].currencies[0];
    assert_eq!(usd_t3.by_day.len(), 3);
    let day_cost_sum: Decimal = usd_t3
        .by_day
        .iter()
        .map(|d| d.metrics.realized_cost.value().expect("known"))
        .fold(Decimal::ZERO, |acc, v| acc + v)
        .normalize();
    let day_net_sum: Decimal = usd_t3
        .by_day
        .iter()
        .map(|d| d.metrics.realized_net_pnl.value().expect("known"))
        .fold(Decimal::ZERO, |acc, v| acc + v)
        .normalize();
    assert_eq!(
        MonetaryAmount::Known(day_cost_sum),
        usd_t3.summary.realized_cost
    );
    assert_eq!(
        MonetaryAmount::Known(day_net_sum),
        usd_t3.summary.realized_net_pnl
    );
    assert_eq!(
        usd_t3
            .realized_curve
            .points
            .last()
            .unwrap()
            .cumulative_realized_cost,
        usd_t3.summary.realized_cost
    );
    assert_eq!(
        usd_t3
            .realized_curve
            .points
            .last()
            .unwrap()
            .cumulative_realized_net_pnl,
        usd_t3.summary.realized_net_pnl
    );
}
