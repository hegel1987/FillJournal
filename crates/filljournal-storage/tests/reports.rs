//! Integration and golden consistency tests for Phase 13 trade reports in
//! `filljournal-storage`.
//!
//! All tests use temporary SQLite databases and synthetic data only.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use filljournal_calc::{
    Decimal, MonetaryAmount, RMultiple, ReportAccountScope, Side, TradeStatus, WinRate,
};
use filljournal_demo::{
    generate_default_dataset, AccountKind as DemoAccountKind, AssetClass as DemoAssetClass,
    Side as DemoSide,
};
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
    JournalStore, NewFillInput, StorageError, TagFilterMode, TradeIdentity, TradeLogEntry,
    TradeLogQuery, TradeReportQuery, TradeRiskInput, TradeTagMutationInput,
    MAX_TRADE_LOG_PAGE_SIZE,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn open_temp_store() -> (TempDir, std::path::PathBuf, JournalStore) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let store = JournalStore::open(&db_path).expect("open temp store");
    (temp_dir, db_path, store)
}

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid decimal")
}

fn create_account(
    store: &mut JournalStore,
    account_id: &str,
    display_name: &str,
    kind: AccountKind,
    base_currency: &str,
) {
    store
        .create_account(&CreateAccountInput {
            account_id: account_id.to_string(),
            display_name: display_name.to_string(),
            account_kind: kind,
            base_currency: base_currency.to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create account");
}

fn create_instrument(
    store: &mut JournalStore,
    symbol: &str,
    root_symbol: &str,
    currency: &str,
    multiplier: &str,
) {
    store
        .create_instrument(&CreateInstrumentInput {
            symbol: symbol.to_string(),
            root_symbol: Some(root_symbol.to_string()),
            name: format!("Synthetic {symbol}"),
            asset_class: AssetClass::Future,
            currency: currency.to_string(),
            multiplier: multiplier.to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("create instrument");
}

fn fetch_all_trade_log_entries(store: &JournalStore, base: &TradeLogQuery) -> Vec<TradeLogEntry> {
    let mut page = 1;
    let mut all = Vec::new();
    loop {
        let mut q = base.clone();
        q.page = page;
        q.page_size = MAX_TRADE_LOG_PAGE_SIZE;
        let res = store.query_trades(&q).expect("query trades page");
        all.extend(res.items);
        if !res.has_next_page {
            break;
        }
        page += 1;
    }
    all
}

fn sum_monetary(amounts: impl Iterator<Item = MonetaryAmount>) -> MonetaryAmount {
    let mut total = Decimal::ZERO;
    for amount in amounts {
        match amount {
            MonetaryAmount::Known(val) => total += val,
            MonetaryAmount::Unknown => return MonetaryAmount::Unknown,
        }
    }
    MonetaryAmount::Known(total.normalize())
}

fn assert_report_matches_trade_log(
    store: &JournalStore,
    log_query: &TradeLogQuery,
    separate_simulation: bool,
) {
    let report_query = TradeReportQuery {
        account_id: log_query.account_id.clone(),
        instrument: log_query.instrument.clone(),
        status: log_query.status,
        date_from: log_query.date_from.clone(),
        date_to: log_query.date_to.clone(),
        tag_ids: log_query.tag_ids.clone(),
        tag_match_mode: log_query.tag_match_mode,
        separate_simulation_accounts: separate_simulation,
    };

    let log_items = fetch_all_trade_log_entries(store, log_query);
    let report = store.query_report(&report_query).expect("query report");

    assert_eq!(report.separate_simulation_accounts, separate_simulation);
    assert_eq!(report.total_trade_count, log_items.len() as u64);
    assert_eq!(report.is_empty, log_items.is_empty());

    let account_kinds: BTreeMap<String, AccountKind> = store
        .list_accounts(true)
        .expect("list accounts")
        .into_iter()
        .map(|a| (a.account_id, a.account_kind))
        .collect();

    // Partition trade log entries by the exact same (scope, currency) keys as the report
    let mut expected_buckets: BTreeMap<(ReportAccountScope, String), Vec<&TradeLogEntry>> =
        BTreeMap::new();
    for entry in &log_items {
        let kind = *account_kinds
            .get(&entry.account_id)
            .expect("account exists");
        let scope = if separate_simulation {
            if kind.is_simulation() {
                ReportAccountScope::Simulation
            } else {
                ReportAccountScope::Live
            }
        } else {
            ReportAccountScope::Combined
        };
        expected_buckets
            .entry((scope, entry.currency.clone()))
            .or_default()
            .push(entry);
    }

    let mut actual_buckets = 0usize;
    for section in &report.sections {
        for currency_report in &section.currencies {
            actual_buckets += 1;
            let entries = expected_buckets
                .get(&(section.scope, currency_report.currency.clone()))
                .expect("expected bucket exists");

            let expected_gross: Decimal = entries
                .iter()
                .map(|e| e.realized_gross_pnl)
                .fold(Decimal::ZERO, |acc, v| acc + v)
                .normalize();
            let expected_comm = sum_monetary(entries.iter().map(|e| e.realized_commission));
            let expected_fee = sum_monetary(entries.iter().map(|e| e.realized_fee));
            let expected_cost = sum_monetary(entries.iter().map(|e| e.realized_cost));
            let expected_net = sum_monetary(entries.iter().map(|e| e.realized_net_pnl));
            let expected_open_cost = sum_monetary(entries.iter().map(|e| e.open_cost));
            let expected_missing = entries.iter().filter(|e| e.has_missing_cost).count() as u64;
            let expected_closed = entries
                .iter()
                .filter(|e| e.status == TradeStatus::Closed)
                .count() as u64;
            let expected_open = entries
                .iter()
                .filter(|e| e.status == TradeStatus::Open)
                .count() as u64;

            assert_eq!(currency_report.summary.trade_count, entries.len() as u64);
            assert_eq!(currency_report.summary.closed_trade_count, expected_closed);
            assert_eq!(currency_report.summary.open_trade_count, expected_open);
            assert_eq!(
                currency_report.summary.missing_cost_trade_count,
                expected_missing
            );
            assert_eq!(
                currency_report.summary.realized_gross_pnl.normalize(),
                expected_gross
            );
            assert_eq!(currency_report.summary.realized_commission, expected_comm);
            assert_eq!(currency_report.summary.realized_fee, expected_fee);
            assert_eq!(currency_report.summary.realized_cost, expected_cost);
            assert_eq!(currency_report.summary.realized_net_pnl, expected_net);
            assert_eq!(currency_report.summary.open_cost, expected_open_cost);

            // Realized curve endpoint matches summary exactly when non-empty
            if let Some(last_point) = currency_report.realized_curve.points.last() {
                assert_eq!(
                    last_point.cumulative_realized_gross_pnl.normalize(),
                    currency_report.summary.realized_gross_pnl.normalize()
                );
                assert_eq!(
                    last_point.cumulative_realized_cost,
                    currency_report.summary.realized_cost
                );
                assert_eq!(
                    last_point.cumulative_realized_net_pnl,
                    currency_report.summary.realized_net_pnl
                );
            } else {
                assert_eq!(currency_report.summary.realized_gross_pnl, Decimal::ZERO);
            }

            // Grouping partitions (by_instrument, by_account, by_day) sum to summary
            let inst_count: u64 = currency_report
                .by_instrument
                .iter()
                .map(|r| r.metrics.trade_count)
                .sum();
            let acc_count: u64 = currency_report
                .by_account
                .iter()
                .map(|r| r.metrics.trade_count)
                .sum();
            let day_closed: u64 = currency_report
                .by_day
                .iter()
                .map(|r| r.metrics.closed_trade_count)
                .sum();
            let day_open: u64 = currency_report
                .by_day
                .iter()
                .map(|r| r.metrics.open_trade_count)
                .sum();
            let day_gross: Decimal = currency_report
                .by_day
                .iter()
                .map(|r| r.metrics.realized_gross_pnl)
                .fold(Decimal::ZERO, |acc, v| acc + v)
                .normalize();
            let day_cost = sum_monetary(
                currency_report
                    .by_day
                    .iter()
                    .map(|r| r.metrics.realized_cost),
            );
            let day_net = sum_monetary(
                currency_report
                    .by_day
                    .iter()
                    .map(|r| r.metrics.realized_net_pnl),
            );
            assert_eq!(inst_count, currency_report.summary.trade_count);
            assert_eq!(acc_count, currency_report.summary.trade_count);
            assert_eq!(day_closed, currency_report.summary.closed_trade_count);
            assert_eq!(day_open, currency_report.summary.open_trade_count);
            assert_eq!(
                day_gross,
                currency_report.summary.realized_gross_pnl.normalize()
            );
            assert_eq!(day_cost, currency_report.summary.realized_cost);
            assert_eq!(day_net, currency_report.summary.realized_net_pnl);
            if !currency_report.has_multi_day_trade_overlap {
                let day_count: u64 = currency_report
                    .by_day
                    .iter()
                    .map(|r| r.metrics.trade_count)
                    .sum();
                assert_eq!(day_count, currency_report.summary.trade_count);
            }
        }
    }
    assert_eq!(actual_buckets, expected_buckets.len());
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

#[test]
fn empty_database_and_unmatched_filter_return_empty_report_matching_trade_log() {
    let (_dir, _db_path, store) = open_temp_store();

    let report = store
        .query_report(&TradeReportQuery::default())
        .expect("empty report");
    assert!(report.is_empty);
    assert!(report.separate_simulation_accounts);
    assert_eq!(report.total_trade_count, 0);
    assert!(report.sections.is_empty());
    assert!(report.currencies.is_empty());

    assert_report_matches_trade_log(&store, &TradeLogQuery::default(), true);
    assert_report_matches_trade_log(&store, &TradeLogQuery::default(), false);
}

#[test]
fn report_matches_trade_log_across_all_filters_separates_sim_and_currencies_and_reports_missing_costs(
) {
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "LIVE-A", "Live Alpha", AccountKind::Live, "USD");
    create_account(&mut store, "SIM-A", "Sim Alpha", AccountKind::Sim, "USD");
    create_account(
        &mut store,
        "DEMO-EUR",
        "Demo Euro",
        AccountKind::Demo,
        "EUR",
    );

    create_instrument(&mut store, "SYN-IDX-H6", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-IDX-M6", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-MET", "SYN-MET", "USD", "10");
    create_instrument(&mut store, "SYN-EUR", "SYN-EUR", "EUR", "10");

    let tag_breakout = store
        .create_tag(&CreateTagInput {
            name: "Breakout".to_string(),
        })
        .expect("create Breakout tag");
    let tag_morning = store
        .create_tag(&CreateTagInput {
            name: "Morning".to_string(),
        })
        .expect("create Morning tag");

    store
        .insert_fills(&[
            // Trade 1: LIVE-A SYN-IDX-H6 (2026-01-05, closed long, gross +100, cost 3, net +97)
            NewFillInput {
                fill_id: "L1-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX-H6".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "L1-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T15:00:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX-H6".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "110".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            // Trade 2: LIVE-A SYN-IDX-M6 (2026-01-06, closed short, gross -40, cost 3, net -43)
            NewFillInput {
                fill_id: "L2-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-06T14:00:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX-M6".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "L2-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-06T14:30:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX-M6".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "108".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            // Trade 3: SIM-A SYN-MET (2026-01-06, closed long, missing fee -> Unknown net, gross +80)
            NewFillInput {
                fill_id: "S1-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-06T16:00:00Z".to_string(),
                account_id: "SIM-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "200".to_string(),
                commission: Some("2.00".to_string()),
                fee: None,
            },
            NewFillInput {
                fill_id: "S1-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-06T16:30:00Z".to_string(),
                account_id: "SIM-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "204".to_string(),
                commission: Some("2.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            // Trade 4: DEMO-EUR SYN-EUR (2026-01-07, closed long, gross +60, cost 2, net +58 EUR)
            NewFillInput {
                fill_id: "E1-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-07T09:00:00Z".to_string(),
                account_id: "DEMO-EUR".to_string(),
                contract: "SYN-EUR".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "300".to_string(),
                commission: Some("0.75".to_string()),
                fee: Some("0.25".to_string()),
            },
            NewFillInput {
                fill_id: "E1-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-07T09:45:00Z".to_string(),
                account_id: "DEMO-EUR".to_string(),
                contract: "SYN-EUR".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "306".to_string(),
                commission: Some("0.75".to_string()),
                fee: Some("0.25".to_string()),
            },
            // Trade 5: LIVE-A SYN-MET (2026-01-07, open long with partial close +30 gross, cost 3, net +27)
            NewFillInput {
                fill_id: "L3-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-07T10:00:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "210".to_string(),
                commission: Some("2.00".to_string()),
                fee: Some("1.00".to_string()),
            },
            NewFillInput {
                fill_id: "L3-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-07T10:30:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "213".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
        ])
        .expect("insert fills");

    let calc = store.recalculate_all().expect("recalculate all");
    assert_eq!(calc.trades.len(), 5);

    // Set risks on LIVE-A closed trades (T1 -> +2R, T2 -> -1R) and SIM-A missing-fee trade (-> Unknown R)
    for trade in &calc.trades {
        let identity = TradeIdentity::from_trade(trade).expect("trade identity");
        match trade.trade_id.as_str() {
            "LIVE-A:SYN-IDX-H6:1" => {
                store
                    .upsert_trade_risk(&TradeRiskInput {
                        expected_identity: identity.clone(),
                        initial_risk: Some("48.5".to_string()),
                    })
                    .expect("set L1 risk");
                store
                    .attach_trade_tag(&TradeTagMutationInput {
                        expected_identity: identity.clone(),
                        tag_id: tag_breakout.tag_id,
                    })
                    .expect("tag L1 Breakout");
                store
                    .attach_trade_tag(&TradeTagMutationInput {
                        expected_identity: identity,
                        tag_id: tag_morning.tag_id,
                    })
                    .expect("tag L1 Morning");
            }
            "LIVE-A:SYN-IDX-M6:1" => {
                store
                    .upsert_trade_risk(&TradeRiskInput {
                        expected_identity: identity.clone(),
                        initial_risk: Some("43".to_string()),
                    })
                    .expect("set L2 risk");
                store
                    .attach_trade_tag(&TradeTagMutationInput {
                        expected_identity: identity,
                        tag_id: tag_breakout.tag_id,
                    })
                    .expect("tag L2 Breakout");
            }
            "SIM-A:SYN-MET:1" => {
                store
                    .upsert_trade_risk(&TradeRiskInput {
                        expected_identity: identity.clone(),
                        initial_risk: Some("40".to_string()),
                    })
                    .expect("set S1 risk");
                store
                    .attach_trade_tag(&TradeTagMutationInput {
                        expected_identity: identity,
                        tag_id: tag_morning.tag_id,
                    })
                    .expect("tag S1 Morning");
            }
            _ => {}
        }
    }

    // Default unfiltered report separates Live (LIVE-A) from Simulation (SIM-A, DEMO-EUR)
    // and keeps EUR separate from USD!
    let full_report = store
        .query_report(&TradeReportQuery::default())
        .expect("full report");
    assert_eq!(full_report.total_trade_count, 5);
    assert_eq!(full_report.live_trade_count, 3);
    assert_eq!(full_report.simulation_trade_count, 2);
    assert_eq!(full_report.missing_cost_trade_count, 1);
    assert_eq!(full_report.missing_fee_trade_count, 1);
    assert_eq!(full_report.currencies, vec!["EUR", "USD"]);
    assert_eq!(full_report.sections.len(), 2);

    // Live section (USD only): L1 (+97, 2R), L2 (-43, -1R), L3 open partial (+27, NotCalculable)
    let live_usd = &full_report.sections[0].currencies[0];
    assert_eq!(full_report.sections[0].scope, ReportAccountScope::Live);
    assert_eq!(live_usd.currency, "USD");
    assert_eq!(live_usd.summary.trade_count, 3);
    assert_eq!(live_usd.summary.closed_trade_count, 2);
    assert_eq!(live_usd.summary.open_trade_count, 1);
    assert_eq!(live_usd.summary.win_rate, WinRate::Calculated(dec("50")));
    assert_eq!(live_usd.summary.realized_gross_pnl, dec("90"));
    assert_eq!(
        live_usd.summary.realized_cost,
        MonetaryAmount::Known(dec("9"))
    );
    assert_eq!(
        live_usd.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("81"))
    );
    assert_eq!(live_usd.summary.total_r, RMultiple::Calculated(dec("1")));
    assert_eq!(
        live_usd.summary.average_r,
        RMultiple::Calculated(dec("0.5"))
    );

    // Simulation section has EUR (DEMO-EUR, clean) and USD (SIM-A, missing fee!)
    let sim_section = &full_report.sections[1];
    assert_eq!(sim_section.scope, ReportAccountScope::Simulation);
    assert_eq!(sim_section.currencies.len(), 2);
    assert_eq!(sim_section.currencies[0].currency, "EUR");
    assert_eq!(
        sim_section.currencies[0].summary.realized_net_pnl,
        MonetaryAmount::Known(dec("58"))
    );
    assert_eq!(sim_section.currencies[1].currency, "USD");
    assert_eq!(
        sim_section.currencies[1].summary.missing_cost_trade_count,
        1
    );
    assert_eq!(
        sim_section.currencies[1].summary.realized_net_pnl,
        MonetaryAmount::Unknown
    );
    assert_eq!(sim_section.currencies[1].summary.win_rate, WinRate::Unknown);
    assert_eq!(
        sim_section.currencies[1].summary.average_r,
        RMultiple::Unknown
    );

    // Exhaustively verify report totals match trade log totals across every filter combination!
    let filter_cases = vec![
        TradeLogQuery::default(),
        TradeLogQuery {
            account_id: Some("LIVE-A".to_string()),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            instrument: Some("SYN-IDX".to_string()),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            instrument: Some("SYN-IDX-H6".to_string()),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            status: Some(TradeStatus::Closed),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            status: Some(TradeStatus::Open),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            date_from: Some("2026-01-06".to_string()),
            date_to: Some("2026-01-07".to_string()),
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            tag_ids: vec![tag_breakout.tag_id],
            tag_match_mode: TagFilterMode::All,
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            tag_ids: vec![tag_breakout.tag_id, tag_morning.tag_id],
            tag_match_mode: TagFilterMode::All,
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            tag_ids: vec![tag_breakout.tag_id, tag_morning.tag_id],
            tag_match_mode: TagFilterMode::Any,
            ..TradeLogQuery::default()
        },
        TradeLogQuery {
            date_from: Some("2026-02-01".to_string()),
            date_to: Some("2026-02-28".to_string()),
            ..TradeLogQuery::default()
        },
    ];

    for query in &filter_cases {
        assert_report_matches_trade_log(&store, query, true);
        assert_report_matches_trade_log(&store, query, false);
    }

    // Invalid date range rejected identically to query_trades
    let invalid_err = store
        .query_report(&TradeReportQuery {
            date_from: Some("2026-01-10".to_string()),
            date_to: Some("2026-01-05".to_string()),
            ..TradeReportQuery::default()
        })
        .expect_err("date_from > date_to must fail");
    assert!(matches!(
        invalid_err,
        StorageError::Validation {
            field: "date_from",
            ..
        }
    ));
}

#[test]
fn synthetic_demo_dataset_report_matches_trade_log_and_readonly_preserves_phase7_application_id() {
    let (_dir, db_path, mut store) = open_temp_store();
    let dataset = generate_default_dataset();

    for acc in &dataset.accounts {
        let kind = match acc.kind {
            DemoAccountKind::Demo => AccountKind::Demo,
            DemoAccountKind::Paper => AccountKind::Paper,
        };
        create_account(&mut store, &acc.account_id, &acc.label, kind, &acc.currency);
    }
    for inst in &dataset.instruments {
        let asset_class = match inst.asset_class {
            DemoAssetClass::SyntheticFuture => AssetClass::Future,
            DemoAssetClass::SyntheticCommodity => AssetClass::Commodity,
            DemoAssetClass::SyntheticEquity => AssetClass::Equity,
        };
        let mult = Decimal::new(inst.point_value_cents, 2)
            .normalize()
            .to_string();
        let tick = Decimal::new(inst.tick_size_cents, 2)
            .normalize()
            .to_string();
        store
            .create_instrument(&CreateInstrumentInput {
                symbol: inst.symbol.clone(),
                root_symbol: Some(inst.symbol.clone()),
                name: inst.name.clone(),
                asset_class,
                currency: inst.currency.clone(),
                multiplier: mult,
                tick_size: Some(tick),
            })
            .expect("create demo instrument");
    }

    let fills: Vec<NewFillInput> = dataset
        .fills
        .iter()
        .enumerate()
        .map(|(idx, f)| NewFillInput {
            fill_id: f.fill_id.clone(),
            order_id: Some(f.order_id.clone()),
            sequence: Some((idx + 1) as u64),
            timestamp_utc: f.timestamp_utc.clone(),
            account_id: f.account_id.clone(),
            contract: f.instrument.clone(),
            side: match f.side {
                DemoSide::Buy => Side::Buy,
                DemoSide::Sell => Side::Sell,
            },
            quantity: f.fill_quantity.to_string(),
            price: Decimal::new(f.price_cents, 2).normalize().to_string(),
            commission: Some(Decimal::new(f.commission_cents, 2).normalize().to_string()),
            fee: f
                .fee_cents
                .map(|c| Decimal::new(c, 2).normalize().to_string()),
        })
        .collect();
    store.insert_fills(&fills).expect("insert demo fills");
    store.recalculate_all().expect("recalculate demo trades");

    // All demo accounts are simulation accounts -> separated cleanly into Simulation section
    let report = store
        .query_report(&TradeReportQuery::default())
        .expect("demo report");
    assert!(!report.is_empty);
    assert_eq!(report.live_trade_count, 0);
    assert_eq!(report.simulation_trade_count, report.total_trade_count);
    assert!(report.missing_cost_trade_count > 0);
    assert_eq!(report.sections.len(), 1);
    assert_eq!(report.sections[0].scope, ReportAccountScope::Simulation);

    assert_report_matches_trade_log(&store, &TradeLogQuery::default(), true);
    assert_report_matches_trade_log(
        &store,
        &TradeLogQuery {
            account_id: Some("DEMO-A".to_string()),
            ..TradeLogQuery::default()
        },
        true,
    );

    // Close RW store, verify read-only open + query_report modifies 0 bytes and creates no sidecars.
    drop(store);
    let before_bytes = fs::read(&db_path).expect("read db bytes");
    let before_sha = sha256_hex(&before_bytes);
    let ro_store = JournalStore::open_readonly(&db_path).expect("open readonly");
    let ro_report = ro_store
        .query_report(&TradeReportQuery::default())
        .expect("readonly query_report");
    assert_eq!(ro_report, report);
    drop(ro_store);
    assert!(!wal_sidecars_exist(&db_path));
    assert_eq!(
        sha256_hex(&fs::read(&db_path).expect("read db after")),
        before_sha
    );

    // Verify Phase 7 application_id gate remains enforced on unrelated SQLite files.
    let foreign_dir = TempDir::new().expect("foreign temp dir");
    let foreign_db = foreign_dir.path().join("unrelated.sqlite3");
    {
        let conn = Connection::open_with_flags(
            &foreign_db,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .expect("create unrelated db");
        conn.execute_batch("CREATE TABLE unrelated (id INTEGER PRIMARY KEY);")
            .expect("create table");
    }
    let foreign_before = fs::read(&foreign_db).expect("read foreign before");
    let open_err = JournalStore::open_readonly(&foreign_db)
        .expect_err("unrelated db without FillJournal application_id must be rejected");
    assert!(matches!(
        open_err,
        StorageError::UnrecognizedDatabase { .. }
    ));
    assert_eq!(
        fs::read(&foreign_db).expect("read foreign after"),
        foreign_before
    );
}

#[test]
fn multi_day_partial_exit_preserves_daily_realized_results_and_curve_in_sqlite_storage() {
    // Regression test in temporary SQLite database for multi-day partial exits:
    //   Buy 2 @ 100 (mult = 5) on 2026-01-05
    //   Sell 1 @ 110 on 2026-01-05 (+50 gross)
    //   Sell 1 @ 95  on 2026-01-06 (-25 gross)
    // Before final exit: Jan 5 = +50 gross, curve = [+50].
    // After final exit:  Jan 5 = +50 gross (unchanged!), Jan 6 = -25 gross,
    //                    curve = [+50, +25], overall summary = +25 (matching Trade Log!).
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "LIVE-A", "Live Alpha", AccountKind::Live, "USD");
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "MD-BUY".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:00:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("2.00".to_string()),
                fee: Some("1.00".to_string()),
            },
            NewFillInput {
                fill_id: "MD-SELL-1".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T15:30:00Z".to_string(),
                account_id: "LIVE-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
        ])
        .expect("insert open + partial close");
    store.recalculate_all().expect("recalculate partial");

    let before_close = store
        .query_report(&TradeReportQuery::default())
        .expect("report before close");
    let before_usd = &before_close.sections[0].currencies[0];
    assert_eq!(before_usd.by_day.len(), 1);
    assert_eq!(before_usd.by_day[0].day_utc, "2026-01-05");
    assert_eq!(before_usd.by_day[0].metrics.realized_gross_pnl, dec("50"));
    assert_eq!(
        before_usd.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(before_usd.realized_curve.points.len(), 1);
    assert_eq!(
        before_usd.realized_curve.points[0].cumulative_realized_gross_pnl,
        dec("50")
    );
    assert_report_matches_trade_log(&store, &TradeLogQuery::default(), true);

    // Record the second-day closing exit at 95 (-25 gross, 3 cost, -28 net)
    store
        .insert_fill(&NewFillInput {
            fill_id: "MD-SELL-2".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: "2026-01-06T14:30:00Z".to_string(),
            account_id: "LIVE-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Sell,
            quantity: "1".to_string(),
            price: "95".to_string(),
            commission: Some("1.00".to_string()),
            fee: Some("0.50".to_string()),
        })
        .expect("insert final close");
    store.recalculate_all().expect("recalculate closed");

    let after_close = store
        .query_report(&TradeReportQuery::default())
        .expect("report after close");
    let after_usd = &after_close.sections[0].currencies[0];

    assert!(after_usd.has_multi_day_trade_overlap);
    assert_eq!(after_usd.summary.trade_count, 1);
    assert_eq!(after_usd.summary.realized_gross_pnl, dec("25"));
    assert_eq!(
        after_usd.summary.realized_cost,
        MonetaryAmount::Known(dec("6"))
    );
    assert_eq!(
        after_usd.summary.realized_net_pnl,
        MonetaryAmount::Known(dec("19"))
    );

    assert_eq!(after_usd.by_day.len(), 2);
    assert_eq!(after_usd.by_day[0].day_utc, "2026-01-05");
    assert_eq!(after_usd.by_day[0].metrics.realized_gross_pnl, dec("50"));
    assert_eq!(
        after_usd.by_day[0].metrics.realized_cost,
        MonetaryAmount::Known(dec("3"))
    );
    assert_eq!(
        after_usd.by_day[0].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("47"))
    );
    assert_eq!(after_usd.by_day[1].day_utc, "2026-01-06");
    assert_eq!(after_usd.by_day[1].metrics.realized_gross_pnl, dec("-25"));
    assert_eq!(
        after_usd.by_day[1].metrics.realized_cost,
        MonetaryAmount::Known(dec("3"))
    );
    assert_eq!(
        after_usd.by_day[1].metrics.realized_net_pnl,
        MonetaryAmount::Known(dec("-28"))
    );

    assert_eq!(after_usd.realized_curve.points.len(), 2);
    assert_eq!(after_usd.realized_curve.points[0].fill_id, "MD-SELL-1");
    assert_eq!(after_usd.realized_curve.points[0].day_utc, "2026-01-05");
    assert_eq!(
        after_usd.realized_curve.points[0].cumulative_realized_gross_pnl,
        dec("50")
    );
    assert_eq!(after_usd.realized_curve.points[1].fill_id, "MD-SELL-2");
    assert_eq!(after_usd.realized_curve.points[1].day_utc, "2026-01-06");
    assert_eq!(
        after_usd.realized_curve.points[1].cumulative_realized_gross_pnl,
        dec("25")
    );
    assert_eq!(
        after_usd.realized_curve.points[1].cumulative_realized_net_pnl,
        MonetaryAmount::Known(dec("19"))
    );

    assert_report_matches_trade_log(&store, &TradeLogQuery::default(), true);
}
